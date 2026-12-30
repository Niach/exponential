//! VAPP-110 — one app's EDITOR ([`Screen::App`], web `app-editor.tsx`,
//! fixtures/apps.json THE EDITOR). #EXP-1732: the editor IS THE session
//! screen (session-screen.json, kind `app`): THE header
//! ([`crate::session_chat::screen_header`]: the app's glyph + the version
//! pill, the name over the subtitle, Publish, THE `…` = #FEED-239's
//! `sessionScreenMenu`: Compact / New conversation into the editor root,
//! App settings in the pane, Export and Delete), THE Tabs on the row
//! (Preview · Data · Events · Versions: on the wide IDE the chat is the pinned left
//! pane, so no Chat segment; opening on Preview); body
//! = the beside rule (`5fr : 7fr`, a hairline between): the CHAT (the
//! member's editor session, [`crate::agent_screen::AgentScreenView::for_app`]:
//! THE transcript and THE composer; the first send
//! `sessions.send({appId, text, deviceId})`) beside the TAB pane:
//! - PREVIEW: the IDE's Exponential UI host ([`crate::exponential_ui_host::IdeHost`])
//!   installs the head package and applies its first template
//!   (`applyTemplate`, a surface minted under `app`) in a 12px frame, repainting
//!   on every synced upsert; a previewed older version sits under the `Viewing v{n}`
//!   banner with Restore and Current. VAPP-179 (`preview.$comment`): a
//!   toolbar row above both = the Desktop | Phone segmented control (the
//!   frame's width: the pane's, or `preview.phoneWidth` px centred) and,
//!   only when the shown package has more than one template, the template
//!   picker (`previewTemplates`, sorted ids); both kept per editor only.
//! - DATA (VAPP-178): the head package's records, browsed and edited
//!   ([`crate::app_data_tab::AppDataTab`]).
//! - EVENTS (#EXP-1850, apps.json `eventsTab`): the app agent's triggers,
//!   the Webhooks group and Recent runs
//!   ([`crate::settings::app_events::AppEventsPane`]); a `woke` run opens
//!   the Chat tab.
//! - VERSIONS: one grouped list, newest first: `v{n}` + the note over
//!   `who · relative time`; the head row = the `Current` badge, every other
//!   row = Preview (ghost, → the Preview tab on that version) + Restore
//!   (outline, `apps.restore` = a NEW head, toast `Restored v{n} as v{m}`).
//! - SETTINGS (the `…`'s App settings): [`crate::settings::app_detail::AppDetailPane`]
//!   in the pane. #FEED-239: the pane leads with THE collapse (tab Chat, the
//!   chat full width, no segment selected).
//!
//! The editor opens on Preview (no tab is kept); the settings nav (Settings
//! → Apps, the sidebar's hover gear, the dev `app:<slug>` settings drive)
//! opens the settings ([`open_app_tab`] with Settings), the dev
//! screen `app:<slug>:<tab>` on that tab (`app:<slug>:preview:phone` = the
//! Phone frame). VAPP-129's floating layout is gone.
//!
//! VAPP-218 (apps.json `screens`): a package with `screens` gets its
//! navigation painted BY THE HOST in the frame (`screen_shell`): the
//! sidebar-rows compact rows in a `sidebarWidth` column + a hairline (the
//! Desktop frame), or the phone tab bar under the surface (the Phone
//! frame); the shown screen = `resolve_screen` of the request (a row/tab
//! tap = that screen with its own params, `app_navigate` = screen + params,
//! a tapped `appScreen` link = [`open_app_screen`]); the template picker is
//! hidden then. The request stays in memory (no route).
//!
//! LIFETIME: entering starts nothing; leaving (a navigation off the screen,
//! the window closing) ENDS the member's live editor session
//! (`sessions.end` on the root); the next send continues it.
//!
//! VAPP-176 (apps.json NEW APP): a DRAFT's empty chat shows the starters
//! ([`crate::agent_screen`]). The editor keys the app by ID: a draft's slug
//! follows the name the agent gives it, so the screen resolves the
//! requested slug once, then follows the id (the navigation entry is
//! replaced by the id, in place). Leaving an EMPTY draft (no editor
//! session) fires `apps.discardDraft`.
//!
//! VAPP-242 (apps.json THE RUN VIEW, [`Screen::AppRun`]): the SAME view in
//! RUN mode ([`AppScreenView::run`]): the PUBLISHED package (never the
//! draft, never Run as) through the same preview host (records, grants, the
//! read-only access, the HostBanner, the consent card) and the screens
//! shell, FULL SCREEN: no header, no toolbar, no frame border or radius;
//! never published = the page-size `copy.runEmpty` with the app glyph. A
//! sidebar row and an `appScreen` link ([`open_app_screen`]) land here;
//! `app_navigate` keeps the screen in memory. Leaving it ends nothing.

use eui_core::theme::Mode;
use eui_gpui::runtime::ExponentialHost;
use gpui::prelude::FluentBuilder as _;
use gpui::{
    div, px, AnyElement, App, AppContext as _, Entity, FontWeight, InteractiveElement as _,
    IntoElement, ParentElement, Render, ScrollHandle, SharedString, StatefulInteractiveElement as _,
    Styled, Subscription, Window,
};
use gpui_component::{
    button::{Button, ButtonVariants as _},
    h_flex, v_flex, ActiveTheme as _, Disableable as _, Icon, Sizable as _,
};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::rc::Rc;

use eui_core::host::{nav_screens, package_screens, resolve_screen, screen_data, ResolvedScreen};
use sync::Store;

use domain::apps::{
    is_draft, preview_template, preview_templates, screen_shell, surface_state, version_label, version_row, viewing_label, EditorTab,
    PreviewFrame, ScreenShell, SurfaceState, VersionRowKind,
    APPS,
};
use domain::rows::AppVersionRow;

use domain::session_screen::{
    session_screen, SessionScreen, SessionScreenCounts, SessionScreenKind, SessionScreenLayout, SessionScreenOpen,
    SessionScreenTab, SESSION_SCREEN,
};

use crate::apps_view::{find_app, version_pill, AppEntry};
use crate::controls::{PointerMenuButtonExt as _, WebControl as _};
use crate::exponential_ui_host::{IdeHost, THEME_ID};
use crate::genui_tabs::{GenuiTabs, TabHeader};
use crate::icons::registry;
use crate::navigation::{screen_team_id, nav_for_window, resolved_screen, Navigation, Screen};

/// The header glyph in its lead disc (the chat header's `disc`, `size-4`).
const HEADER_GLYPH_PX: f32 = 16.;

/// VAPP-177: the tab the next editor of `app` opens on (the settings nav's
/// request), consumed by the editor that shows that app.
#[derive(Default)]
struct AppTabRequest(Option<(String, EditorTab)>);

impl gpui::Global for AppTabRequest {}

/// VAPP-177: open `app`'s editor (id or slug) on `tab` (Settings → Apps,
/// the sidebar's hover gear, the `app:<slug>` settings drive); `replace` =
/// the web's redirect (the navigation entry replaced in place).
pub(crate) fn open_app_tab(window: &Window, cx: &mut App, app: String, tab: EditorTab, replace: bool) {
    cx.set_global(AppTabRequest(Some((app.clone(), tab))));
    let screen = Screen::App { app };
    if replace {
        crate::navigation::navigate_replace(window, cx, screen);
    } else {
        crate::navigation::navigate(window, cx, screen);
    }
}

/// VAPP-218: the screen (+ params) the next editor of an app opens its
/// Preview on (a tapped `appScreen` link), consumed like [`AppTabRequest`].
#[derive(Default)]
struct AppScreenRequest(Option<(String, String, serde_json::Map<String, Value>)>);

impl gpui::Global for AppScreenRequest {}

/// VAPP-218 (app-link.json `appScreen`): VAPP-242 open `app`'s RUN VIEW
/// (id or slug) showing `screen` with `params`.
pub(crate) fn open_app_screen(
    window: &Window,
    cx: &mut App,
    app: String,
    screen: String,
    params: serde_json::Map<String, Value>,
) {
    cx.set_global(AppScreenRequest(Some((app.clone(), screen, params))));
    crate::navigation::navigate(window, cx, Screen::AppRun { app });
}

/// #VAPP-356 (inbox-route.json `app`): an app's own notification opens the
/// app's RUN VIEW on `screen`, else on its home.
pub(crate) fn open_target(
    window: &Window,
    cx: &mut App,
    app_id: String,
    screen: Option<String>,
    params: std::collections::BTreeMap<String, String>,
) {
    match screen {
        Some(screen) => {
            let params = params.into_iter().map(|(name, value)| (name, Value::String(value))).collect();
            open_app_screen(window, cx, app_id, screen, params);
        }
        None => crate::navigation::navigate(window, cx, Screen::AppRun { app: app_id }),
    }
}

/// The pending screen request for the editor `shows` answers for, consumed.
fn take_screen_request(shows: impl Fn(&str) -> bool, cx: &mut App) -> Option<(String, serde_json::Map<String, Value>)> {
    let request = cx.try_global::<AppScreenRequest>()?.0.as_ref()?;
    if !shows(&request.0) {
        return None;
    }
    let (_, screen, params) = request.clone();
    cx.set_global(AppScreenRequest(None));
    Some((screen, params))
}

/// The pending tab request for the editor `shows` answers for, consumed.
fn take_tab_request(shows: impl Fn(&str) -> bool, cx: &mut App) -> Option<EditorTab> {
    let request = cx.try_global::<AppTabRequest>()?.0.as_ref()?;
    if !shows(&request.0) {
        return None;
    }
    let tab = request.1;
    cx.set_global(AppTabRequest(None));
    Some(tab)
}

/// VAPP-177: a dev-screen app spec `<slug>[:<tab>[:<frame>]]` → the app,
/// the tab and (VAPP-179) the preview frame asked for
/// (`app:working-hours:versions`, `app:team-dashboard:preview:phone`;
/// slugs and ids carry no `:`).
pub(crate) fn split_app_spec(spec: &str) -> (&str, Option<&str>, Option<&str>) {
    let mut parts = spec.splitn(3, ':');
    let app = parts.next().unwrap_or(spec);
    (app, parts.next(), parts.next())
}

/// #EXP-1732: a requested tab id (the settings nav's, the dev drive's; the
/// legacy ids included) on THE session screen of an app: the tab on show
/// and whether the settings open (`settings` = the `…`'s App settings).
pub(crate) fn requested_tab(requested: Option<&str>) -> (SessionScreenTab, bool) {
    let screen = session_screen(SessionScreenKind::App.as_str(), true, requested, None, SessionScreenCounts::default(), false);
    (screen.active, screen.open == Some(SessionScreenOpen::Settings))
}

/// DEV-ONLY: the tab `EXP_DEV_SCREEN=app:<slug>:<tab>` asks of the first
/// editor that shows that app (once).
fn dev_tab(shows: impl Fn(&str) -> bool) -> Option<String> {
    static TAKEN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    let spec = std::env::var("EXP_DEV_SCREEN").ok()?;
    let (app, tab, _) = split_app_spec(spec.trim().strip_prefix("app:")?);
    let tab = tab?;
    if !shows(app) || TAKEN.swap(true, std::sync::atomic::Ordering::SeqCst) {
        return None;
    }
    Some(tab.to_string())
}

/// DEV-ONLY (VAPP-179): the preview frame `EXP_DEV_SCREEN=app:<slug>:<tab>:<frame>`
/// asks of the first editor that shows that app (once).
fn dev_frame(shows: impl Fn(&str) -> bool) -> Option<PreviewFrame> {
    static TAKEN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    let spec = std::env::var("EXP_DEV_SCREEN").ok()?;
    let (app, _, frame) = split_app_spec(spec.trim().strip_prefix("app:")?);
    let frame = PreviewFrame::parse(frame?)?;
    if !shows(app) || TAKEN.swap(true, std::sync::atomic::Ordering::SeqCst) {
        return None;
    }
    Some(frame)
}

/// DEV-ONLY: split a run drive's `<slug>[/<screen>]`
/// (`run:crm/contacts`, `run:leave-planner/timeline`; slugs carry no `/`).
pub(crate) fn split_run_spec(spec: &str) -> (&str, Option<&str>) {
    match spec.split_once('/') {
        Some((app, screen)) if !screen.is_empty() => (app, Some(screen)),
        Some((app, _)) => (app, None),
        None => (spec, None),
    }
}

/// DEV-ONLY: the screen `EXP_DEV_SCREEN=run:<slug>/<screen>` asks of the first
/// run view that shows that app (once).
fn dev_run_screen(shows: impl Fn(&str) -> bool) -> Option<String> {
    static TAKEN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    let spec = std::env::var("EXP_DEV_SCREEN").ok()?;
    let (app, screen) = split_run_spec(spec.trim().strip_prefix("run:")?);
    let screen = screen?;
    if !shows(app) || TAKEN.swap(true, std::sync::atomic::Ordering::SeqCst) {
        return None;
    }
    Some(screen.to_string())
}

fn ide_mode(cx: &App) -> Mode {
    if cx.theme().mode.is_dark() {
        Mode::Dark
    } else {
        Mode::Light
    }
}

/// The tab / window title of [`crate::navigation::Screen::App`]: the app's
/// name, the page's title while it syncs.
pub(crate) fn app_tab_title(app: &str, cx: &App) -> SharedString {
    if let Some(title) = crate::local_app_screen::title(app, cx) {
        return title;
    }
    find_app(app, None, cx)
        .map(|entry| SharedString::from(entry.name))
        .unwrap_or_else(|| APPS.copy.title.clone().into())
}

/// The `applyTemplate` message the preview sends (the web's, byte for
/// byte): VAPP-179 the `picked` template while the package has it, else the
/// first of the sorted ids (`previewTemplate`, `templateCases`).
pub(crate) fn apply_template_message(pkg: &Value, picked: Option<&str>, surface_id: &str) -> Option<Value> {
    let template = preview_template(Some(pkg), picked)?;
    Some(json!({
        "version": eui_core::catalog::A2UI_VERSION,
        "applyTemplate": {
            "surfaceId": surface_id,
            "templateId": template,
            "packageId": pkg.get("id").cloned().unwrap_or(Value::Null),
        }
    }))
}

/// VAPP-218: the `applyTemplate` of a resolved screen: its template with
/// the data `{params}` (eUI `screenData`).
pub(crate) fn apply_screen_message(pkg: &Value, screen: &ResolvedScreen, surface_id: &str) -> Value {
    json!({
        "version": eui_core::catalog::A2UI_VERSION,
        "applyTemplate": {
            "surfaceId": surface_id,
            "templateId": screen.screen,
            "packageId": pkg.get("id").cloned().unwrap_or(Value::Null),
            "data": screen_data(screen),
        }
    })
}

/// Round 9 §1.4: the shown screen (else the `picked` template) onto a fresh
/// surface: a minted id, the template on it, and only then the `old` surface
/// goes, so it paints until the new one exists. Surface ids are unique for the
/// router's lifetime, so the old id can never come back. The new id.
fn open_surface(host: &Entity<ExponentialHost>, pkg: &Value, screen: Option<&ResolvedScreen>, picked: Option<&str>, old: Option<&str>, cx: &mut App) -> String {
    host.update(cx, |host, cx| {
        let surface_id = host.mint_surface_id(&APPS.preview.surface_id);
        let message = match screen {
            Some(screen) => Some(apply_screen_message(pkg, screen, &surface_id)),
            None => apply_template_message(pkg, picked, &surface_id),
        };
        if let Some(message) = message {
            host.receive_trusted(&message, cx);
        }
        if let Some(old) = old {
            host.receive(&json!({"version": eui_core::catalog::A2UI_VERSION, "deleteSurface": {"surfaceId": old}}), cx);
        }
        surface_id
    })
}

/// VAPP-218: a screen's eUI icon by name, unknown or none = the
/// placeholder.
fn screen_icon(name: Option<&str>) -> crate::icons::ExpIcon {
    name.and_then(|name| registry::concept_by_name(name).or_else(|| registry::icon_by_name(name)))
        .unwrap_or(registry::UI_ICON_PLACEHOLDER)
}

/// The preview's live host: the package it renders (its JSON = the key a
/// new version replaces it on) and the host itself.
struct Preview {
    key: String,
    /// The shown template (+ the screen's params): a new one re-opens the
    /// surface on the same host.
    template: String,
    /// The painted surface: minted per open (round 9 §1.4).
    surface_id: String,
    ide: IdeHost,
    _observe: Subscription,
}

pub struct AppScreenView {
    /// The id or slug the screen was opened with.
    requested: String,
    /// VAPP-242: THE RUN VIEW (the published package, full screen), not
    /// the editor.
    run: bool,
    /// VAPP-176: the `apps` row id once resolved; the screen follows it
    /// (a draft's slug changes when the agent names it).
    app_id: Option<String>,
    /// The leave already ran (the panel's `leave`, then the release).
    left: bool,
    nav: Entity<Navigation>,
    app: Option<AppEntry>,
    versions: Vec<AppVersionRow>,
    /// The chat pane, built once the app resolves.
    chat: Option<Entity<crate::agent_screen::AgentScreenView>>,
    /// #EXP-1729 (apps.json `editorHeader`): the header's `status · device`
    /// subtitle off the chat (its root and the composer's device),
    /// repainted only when it changes.
    /// #EXP-1732: with its DEVICE part alone (the subtitle = THE tree's
    /// word · this part, in the header's tone).
    editor_header: Option<(domain::apps::EditorHeader, String)>,
    preview: Option<Preview>,
    /// The version being previewed (`None` = the head) and its package.
    viewing: Option<i64>,
    viewing_package: Option<Value>,
    /// #VAPP-324: the last projection of the shown envelope (its key: which
    /// envelope + the row's `updated_at`), so a render never re-projects.
    projected: std::cell::RefCell<Option<(String, Option<crate::app_express::Projected>)>>,
    restoring: bool,
    /// eApps V1 (#VAPP-210): the version a Publish is running for.
    publishing: Option<i64>,
    /// The editor root this screen saw last (a draft with one is kept on leave).
    live_root: Option<String>,
    preview_scroll: ScrollHandle,
    versions_scroll: ScrollHandle,
    settings_scroll: ScrollHandle,
    /// #EXP-1732: the header tab on show (session-screen.json, kind `app`).
    tab: SessionScreenTab,
    /// #EXP-1732: the settings open in the pane (THE `…`'s App settings).
    settings_open: bool,
    /// VAPP-177: the settings body, built once the app resolves.
    settings: Option<Entity<crate::settings::app_detail::AppDetailPane>>,
    /// VAPP-178: the Data tab's body, built once the app resolves.
    data: Option<Entity<crate::app_data_tab::AppDataTab>>,
    /// #EXP-1850: the Events tab's body, built with the chat.
    events: Option<Entity<crate::settings::app_events::AppEventsPane>>,
    events_scroll: ScrollHandle,
    /// VAPP-179: the preview frame (`preview.defaultFrame` on open).
    frame: PreviewFrame,
    /// VAPP-179: the picked template (`None` = the default; an id the shown
    /// package lacks falls back to it).
    picked_template: Option<String>,
    /// VAPP-218: the requested screen (`None` = the first) and its params;
    /// `resolve_screen` falls back to the first when the package lacks it.
    screen: Option<String>,
    screen_params: serde_json::Map<String, Value>,
    /// VAPP-198: Run as (`None` = me) and the app's non-Full access levels
    /// (`appAccess.levels`, owners) for that app.
    run_as: Option<String>,
    access_levels: Option<(String, HashMap<String, String>)>,
    _subscriptions: Vec<Subscription>,
}

impl AppScreenView {
    pub fn new(requested: String, window: &mut Window, cx: &mut gpui::Context<Self>) -> Self {
        Self::build(requested, false, window, cx)
    }

    /// VAPP-242: THE RUN VIEW of `requested` (id or slug).
    pub fn run(requested: String, window: &mut Window, cx: &mut gpui::Context<Self>) -> Self {
        Self::build(requested, true, window, cx)
    }

    /// VAPP-242: whether this is THE RUN VIEW (else the editor).
    pub(crate) fn is_run(&self) -> bool {
        self.run
    }

    fn build(requested: String, run: bool, window: &mut Window, cx: &mut gpui::Context<Self>) -> Self {
        let nav = nav_for_window(window, cx);
        let mut subscriptions = vec![cx.observe_global::<gpui_component::Theme>(|this, cx| {
            let mode = ide_mode(cx);
            if let Some(preview) = &this.preview {
                preview.ide.host.update(cx, |host, cx| host.set_mode(mode, cx));
            }
        })];
        if let Some(store) = Store::try_global(cx) {
            let collections = store.collections().clone();
            subscriptions.push(cx.observe_in(&collections.apps, window, |this, _, window, cx| this.refresh(window, cx)));
            subscriptions.push(cx.observe_in(&collections.app_versions, window, |this, _, window, cx| {
                this.refresh(window, cx)
            }));
            subscriptions.push(cx.observe_in(&collections.sessions, window, |this, _, window, cx| {
                this.refresh(window, cx)
            }));
            subscriptions.push(cx.observe(&collections.users, |_, _, cx| cx.notify()));
        }
        // VAPP-235: the header's pending glyph follows the record outbox.
        if let Some(outbox) = crate::app_outbox::record_outbox(cx) {
            subscriptions.push(cx.observe(&outbox, |_, _, cx| cx.notify()));
        }
        // VAPP-177: the settings nav asking this editor for a tab.
        subscriptions.push(cx.observe_global::<AppTabRequest>(|this, cx| {
            if this.run {
                return;
            }
            let shows = |app: &str| this.shows(app);
            if let Some(tab) = take_tab_request(shows, cx) {
                (this.tab, this.settings_open) = requested_tab(Some(tab.as_str()));
                cx.notify();
            }
        }));
        // VAPP-218 + VAPP-242: a tapped `appScreen` link while this run view
        // is open.
        subscriptions.push(cx.observe_global::<AppScreenRequest>(|this, cx| {
            if !this.run {
                return;
            }
            if let Some((screen, params)) = take_screen_request(|app| this.shows(app), cx) {
                this.request_screen(screen, params, cx);
            }
        }));
        // Leaving discards an empty draft (#EXP-1849: and ends nothing): the
        // screens panel drops this view on a navigation off it, the window
        // drops it on close.
        cx.on_release(|this, cx| this.discard_empty_draft(cx)).detach();
        let (tab, settings_open) = requested_tab(None);
        let mut this = Self {
            requested,
            run,
            app_id: None,
            left: false,
            nav,
            app: None,
            versions: Vec::new(),
            chat: None,
            editor_header: None,
            preview: None,
            viewing: None,
            viewing_package: None,
            projected: Default::default(),
            publishing: None,
            restoring: false,
            live_root: None,
            preview_scroll: ScrollHandle::new(),
            versions_scroll: ScrollHandle::new(),
            settings_scroll: ScrollHandle::new(),
            tab,
            settings_open,
            settings: None,
            data: None,
            events: None,
            events_scroll: ScrollHandle::new(),
            frame: PreviewFrame::default_frame(),
            picked_template: None,
            screen: None,
            screen_params: serde_json::Map::new(),
            run_as: None,
            access_levels: None,
            _subscriptions: subscriptions,
        };
        this.refresh(window, cx);
        if run {
            // VAPP-242: the run view is wide (`screenShell(n, phone: false)`).
            this.frame = PreviewFrame::Desktop;
            if let Some((screen, params)) = take_screen_request(|app| this.shows(app), cx) {
                this.request_screen(screen, params, cx);
            } else if let Some(screen) = dev_run_screen(|app| this.shows(app)) {
                this.request_screen(screen, serde_json::Map::new(), cx);
            }
            return this;
        }
        // VAPP-177: the editor opens on the default tab unless the settings
        // nav (or the dev screen) asked for one.
        let requested = take_tab_request(|app| this.shows(app), cx)
            .map(|tab| tab.as_str().to_string())
            .or_else(|| dev_tab(|app| this.shows(app)));
        if let Some(tab) = requested {
            (this.tab, this.settings_open) = requested_tab(Some(tab.as_str()));
        }
        if let Some(frame) = dev_frame(|app| this.shows(app)) {
            this.frame = frame;
        }
        this
    }

    /// VAPP-218: open `screen` with `params` (a row/tab tap = no params, an
    /// `app_navigate`, a link); a new screen = a fresh host.
    fn request_screen(&mut self, screen: String, params: serde_json::Map<String, Value>, cx: &mut gpui::Context<Self>) {
        self.screen = Some(screen);
        self.screen_params = params;
        self.sync_preview(cx);
        cx.notify();
    }

    /// VAPP-218: the screen the preview shows for `pkg` (`None` = the
    /// package declares no screens).
    fn resolved_screen(&self, pkg: &Value) -> Option<ResolvedScreen> {
        resolve_screen(pkg, self.screen.as_deref(), Some(&Value::Object(self.screen_params.clone())))
    }

    fn set_frame(&mut self, frame: PreviewFrame, cx: &mut gpui::Context<Self>) {
        if self.frame != frame {
            self.frame = frame;
            cx.notify();
        }
    }

    /// VAPP-198: the Run as options (`runAsCases`) for the app's team: the
    /// members with their names and roles; `None` = no picker.
    fn run_as_choices(&self, cx: &App) -> Option<Vec<domain::apps::RunAsOption>> {
        let team_id = self.app.as_ref()?.row.as_ref()?.team_id.clone()?;
        let store = Store::try_global(cx)?;
        let me = crate::queries::active_account(cx).map(|a| a.user_id);
        let users = store.collections().users.read(cx);
        let members: Vec<(String, Option<String>, String)> = store
            .collections()
            .team_members
            .read(cx)
            .iter()
            .filter(|m| m.team_id == team_id)
            .map(|m| (m.user_id.clone(), users.get(&m.user_id).and_then(|u| u.name.clone()), m.role.clone().unwrap_or_else(|| "member".into())))
            .collect();
        let role = members.iter().find(|(id, _, _)| Some(id) == me.as_ref()).map(|(_, _, role)| role.clone());
        domain::apps::run_as_options(&members, me.as_deref(), role.as_deref())
    }

    /// VAPP-198: the member the preview runs as (`None` = me).
    fn run_as(&self, pkg: &Value, cx: &App) -> Option<crate::exponential_ui_host::RunAs> {
        let id = self.run_as.clone()?;
        let app_id = self.app.as_ref()?.id.clone();
        let label = self.run_as_choices(cx)?.into_iter().find(|o| o.value == id)?.label;
        let team_id = self.app.as_ref()?.row.as_ref()?.team_id.clone()?;
        let role = Store::try_global(cx)?
            .collections()
            .team_members
            .read(cx)
            .iter()
            .find(|m| m.team_id == team_id && m.user_id == id)
            .and_then(|m| m.role.clone())
            .unwrap_or_else(|| "member".into());
        let access = self.access_levels.as_ref().filter(|(app, _)| *app == app_id).and_then(|(_, levels)| levels.get(&id).cloned());
        Some(crate::exponential_ui_host::RunAs { id, name: label, role, access, kinds: pkg.get("records").map(Value::to_string).unwrap_or_default() })
    }

    /// VAPP-198: run the preview as `member` (`None` = me); the first pick
    /// fetches the app's access levels (owners only).
    fn pick_run_as(&mut self, member: Option<String>, cx: &mut gpui::Context<Self>) {
        self.run_as = member;
        let app_id = self.app.as_ref().map(|a| a.id.clone());
        if let (Some(app_id), Some(trpc)) = (app_id.filter(|id| self.access_levels.as_ref().map(|(a, _)| a) != Some(id)), crate::queries::trpc_client(cx)) {
            cx.spawn(async move |this, cx| {
                let id = app_id.clone();
                let result = cx.background_executor().spawn(async move { api::app_access::levels(&trpc, &id) }).await;
                let _ = this.update(cx, |this, cx| {
                    this.access_levels = Some((app_id, result.map(|r| r.levels).unwrap_or_default()));
                    this.sync_preview(cx);
                    cx.notify();
                });
            })
            .detach();
        }
        self.sync_preview(cx);
        cx.notify();
    }

    /// VAPP-179: show `template` (the host re-syncs on the new key).
    fn pick_template(&mut self, template: String, cx: &mut gpui::Context<Self>) {
        self.picked_template = Some(template);
        self.sync_preview(cx);
        cx.notify();
    }

    /// #EXP-1732: pick a header tab (the active one too); the opened
    /// settings close. #FEED-239: THE collapse = Chat (no segment shows).
    fn set_tab(&mut self, tab: SessionScreenTab, cx: &mut gpui::Context<Self>) {
        self.settings_open = false;
        self.tab = tab;
        cx.notify();
    }

    /// The member's editor session (the tree root), once the first send
    /// made it.
    fn editor_root(&self, cx: &App) -> Option<domain::rows::SessionRow> {
        self.app.as_ref().and_then(|app| crate::session_data::my_editor_session(&app.id, cx))
    }

    /// #EXP-1732: this editor's `session_screen` (kind `app`, the IDE is
    /// wide).
    /// #FEED-239: an app's tabs carry no counts (no Sessions / Results).
    fn screen(&self) -> SessionScreen {
        let open = self.settings_open.then_some(SessionScreenOpen::Settings.as_str());
        // #EXP-2999: nothing to preview yet = the chat alone.
        let blank = self.app.as_ref().is_some_and(|app| is_draft(app.head_version));
        session_screen(SessionScreenKind::App.as_str(), true, Some(self.tab.as_str()), open, SessionScreenCounts::default(), blank)
    }

    /// Whether this view shows `app` (the id or slug it was opened with,
    /// the resolved id, or the app's current slug).
    pub(crate) fn shows(&self, app: &str) -> bool {
        self.requested == app
            || self.app_id.as_deref() == Some(app)
            || self.app.as_ref().is_some_and(|entry| entry.slug == app)
    }

    fn refresh(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) {
        let team_id = screen_team_id(&self.nav, cx);
        // VAPP-176: by id once resolved, so a slug change never loses it.
        let key = self.app_id.clone().unwrap_or_else(|| self.requested.clone());
        self.app = find_app(&key, team_id.as_deref(), cx);
        let app_id = self.app.as_ref().map(|app| app.id.clone());
        if let Some(id) = app_id.clone().filter(|id| self.app_id.as_ref() != Some(id)) {
            self.app_id = Some(id.clone());
            // The navigation entry names the app by id from now on (the
            // tab title, the rail's highlight), replaced in place.
            let run = self.run;
            let screen = move |app: String| if run { Screen::AppRun { app } } else { Screen::App { app } };
            let requested = screen(self.requested.clone());
            if id != self.requested && resolved_screen(&self.nav, cx).as_ref() == Some(&requested) {
                cx.defer_in(window, move |_, window, cx| {
                    crate::navigation::navigate_replace(window, cx, screen(id));
                });
            }
        }
        self.versions = app_id
            .as_deref()
            .and_then(|app_id| {
                Store::try_global(cx).map(|store| {
                    let mut rows: Vec<AppVersionRow> = store
                        .collections()
                        .app_versions
                        .read(cx)
                        .iter()
                        .filter(|row| row.app_id == app_id)
                        .cloned()
                        .collect();
                    rows.sort_by(|a, b| b.number.cmp(&a.number));
                    rows
                })
            })
            .unwrap_or_default();
        if let Some(app_id) = &app_id {
            if self.data.is_none() {
                let app_id = app_id.clone();
                let data = cx.new(|cx| crate::app_data_tab::AppDataTab::new(app_id.clone(), cx));
                // VAPP-200: the access it fetches decides the preview's read-only.
                self._subscriptions.push(cx.observe(&data, |this, _, cx| this.sync_preview(cx)));
                self.data = Some(data);
                // VAPP-242: the run view is the host alone (no chat, no tabs).
                if !self.run {
                    let chat = cx.new(|cx| crate::agent_screen::AgentScreenView::for_app(app_id.clone(), window, cx));
                    self.editor_header = chat.read(cx).editor_header();
                    self._subscriptions.push(cx.observe(&chat, |this, chat, cx| {
                        let header = chat.read(cx).editor_header();
                        if header != this.editor_header {
                            this.editor_header = header;
                            cx.notify();
                        }
                    }));
                    self.chat = Some(chat);
                    self.settings =
                        Some(cx.new(|cx| crate::settings::app_detail::AppDetailPane::new(app_id.clone(), window, cx)));
                    // #EXP-1850: a `woke` run opens the Chat tab.
                    let events = cx.new(|cx| crate::settings::app_events::AppEventsPane::new(app_id, window, cx));
                    self._subscriptions.push(cx.subscribe(&events, |this, _, _: &crate::settings::app_events::OpenChat, cx| {
                        this.set_tab(SessionScreenTab::Chat, cx);
                    }));
                    self.events = Some(events);
                }
            }
            if !self.run {
                if let Some(root) = crate::session_data::my_editor_session(app_id, cx) {
                    self.live_root = Some(root.id);
                }
            }
        }
        // The version being viewed became the preview's default: drop the pick.
        if self.viewing.is_some() && self.viewing == Some(self.default_shown(cx)) {
            self.viewing = None;
            self.viewing_package = None;
        }
        self.sync_preview(cx);
        cx.notify();
    }

    /// eApps V1: my editor session for this app is live (not ended).
    fn editing(&self, cx: &App) -> bool {
        self.app
            .as_ref()
            .and_then(|app| crate::session_data::my_editor_session(&app.id, cx))
            .is_some_and(|root| root.status.as_deref() != Some(domain::contract::SESSION_STATUS_ENDED))
    }

    /// eApps V1 (`shownVersion`): the version the preview shows unpicked.
    fn default_shown(&self, cx: &App) -> i64 {
        self.app.as_ref().map_or(0, |app| domain::apps::shown_version(app.versions(), self.editing(cx), None))
    }

    /// eApps V1: the viewer may write the app (access `write`): Publish.
    fn can_write(&self, cx: &App) -> bool {
        self.data.as_ref().is_none_or(|data| data.read(cx).access().is_none_or(|level| level == "write"))
    }

    /// #VAPP-324: the format 7 ENVELOPE the preview shows (`shownVersion`)
    /// and its cache key: the run view = the published `express`; the
    /// editor = a picked version's, else the head's (`express_draft ??
    /// express`) or the published one's. Never the format 6 `package`.
    fn shown_envelope(&self, cx: &App) -> Option<(String, Value)> {
        let app = self.app.as_ref()?;
        let row = app.row.as_ref()?;
        let at = row.updated_at.clone().unwrap_or_default();
        let published = || row.express.clone().filter(Value::is_object);
        // VAPP-242: the run view runs the PUBLISHED package only.
        if self.run {
            return (app.published_version > 0).then(published).flatten().map(|e| (format!("published:{at}"), e));
        }
        let shown = domain::apps::shown_version(app.versions(), self.editing(cx), self.viewing);
        if shown == 0 {
            return None;
        }
        if shown == app.head_version {
            return row.express_draft.clone().filter(Value::is_object).or_else(published).map(|e| (format!("head:{at}"), e));
        }
        if shown == app.published_version {
            return published().map(|e| (format!("published:{at}"), e));
        }
        self.viewing_package.clone().filter(Value::is_object).map(|e| (format!("v{shown}:{}", e.get("hash").and_then(Value::as_str).unwrap_or_default()), e))
    }

    /// The envelope's projection (cached per key); `None` = no envelope.
    /// A refused envelope (not format 7) projects to nothing, so the host
    /// refuses the raw envelope: `copy.needsUpdate`.
    fn shown_projection(&self, cx: &App) -> Option<(Value, Option<crate::app_express::Projected>)> {
        let (key, envelope) = self.shown_envelope(cx)?;
        if let Some((k, p)) = &*self.projected.borrow() {
            if *k == key {
                return Some((envelope, p.clone()));
            }
        }
        let p = match crate::app_express::project(&envelope, &[]) {
            Ok(p) => Some(p),
            Err(why) => {
                log::warn!("[app] the app's format 7 envelope was refused: {why}");
                None
            }
        };
        *self.projected.borrow_mut() = Some((key, p.clone()));
        Some((envelope, p))
    }

    /// The package the preview paints: the shown envelope's marked view
    /// (a refused envelope as it is, which the host refuses).
    fn shown_package(&self, cx: &App) -> Option<Value> {
        let (envelope, p) = self.shown_projection(cx)?;
        Some(p.map_or(envelope, |p| p.view))
    }

    /// eApps R8 (apps.json `migrationCases`): previewing a version other than
    /// the published one: the published package's `version` the records are
    /// read through (the draft's migrations, copies only); `None` = as stored.
    fn migrate_from(&self, cx: &App) -> Option<String> {
        if self.run {
            return None;
        }
        let app = self.app.as_ref()?;
        let shown = domain::apps::shown_version(app.versions(), self.editing(cx), self.viewing);
        if app.published_version == 0 || shown == app.published_version {
            return None;
        }
        app.row.as_ref()?.package.as_ref()?.get("version")?.as_str().map(str::to_string)
    }

    /// eApps V1: the shown version is the one the grants were made on.
    fn shows_grant_version(&self, cx: &App) -> bool {
        // VAPP-242: the run view shows the published version = the grants'.
        if self.run {
            return self.app.as_ref().is_some_and(|app| {
                app.published_version > 0 && domain::apps::grant_version(app.versions()) == app.published_version
            });
        }
        self.app.as_ref().is_some_and(|app| {
            domain::apps::shown_version(app.versions(), self.editing(cx), self.viewing) == domain::apps::grant_version(app.versions())
        })
    }

    /// A new package = a fresh host (the web keys its `PackageSurface` on
    /// the package), so every synced upsert repaints.
    fn sync_preview(&mut self, cx: &mut gpui::Context<Self>) {
        let pkg = self.shown_package(cx);
        let grants = self.shows_grant_version(cx);
        // The key carries the grants flag: only the version the grants were
        // made on reads them (`grantVersion`).
        // VAPP-179: and the template shown (a pick = a fresh host).
        // VAPP-218: with screens, the resolved screen and its params instead.
        let resolved = pkg.as_ref().and_then(|pkg| self.resolved_screen(pkg));
        let template = match &resolved {
            Some(screen) => format!("{}{}", screen.screen, Value::Object(screen.params.clone())),
            None => preview_template(pkg.as_ref(), self.picked_template.as_deref()).unwrap_or_default(),
        };
        let run_as = pkg.as_ref().and_then(|pkg| self.run_as(pkg, cx));
        // VAPP-200: at app access `read` (the Run as member's, else mine)
        // the app's own writing controls paint disabled.
        let access = match &run_as {
            Some(r) => r.access.clone(),
            None => self.data.as_ref().and_then(|d| d.read(cx).access().map(str::to_string)),
        };
        let read_only = access.as_deref() == Some("read");
        let key = format!(
            "{}:{template}:{:?}:{read_only}:{}",
            grants,
            run_as,
            pkg.as_ref().map(Value::to_string).unwrap_or_default()
        );
        if let Some(preview) = self.preview.as_mut().filter(|p| p.key == key) {
            if preview.template != template {
                if let Some(pkg) = &pkg {
                    let opened = open_surface(&preview.ide.host, pkg, resolved.as_ref(), self.picked_template.as_deref(), Some(&preview.surface_id), cx);
                    preview.surface_id = opened;
                    preview.template = template;
                    cx.notify();
                }
            }
            return;
        }
        if let Some(old) = self.preview.take() {
            old.ide.host.update(cx, |host, cx| host.close(cx));
        }
        let Some(pkg) = pkg else { return };
        let theme = pkg.get("theme").cloned().unwrap_or_else(|| Value::String(THEME_ID.to_string()));
        let migrate_from = self.migrate_from(cx);
        // VAPP-122: the editor's app keeps its records (`records:<kind>`,
        // `records_*`).
        let scope = self.app.as_ref().map(|app| crate::exponential_ui_host::HostScope {
            app_id: app.id.clone(),
            team_id: app.row.as_ref().and_then(|row| row.team_id.clone()),
            grants,
            run_as: run_as.clone(),
            read_only,
            records: pkg.get("records").cloned(),
            migrate_from: migrate_from.clone().filter(|_| pkg.get("migrations").is_some_and(|m| m.as_array().is_some_and(|l| !l.is_empty()))).map(|from| (from, serde_json::json!({ "migrations": pkg["migrations"].clone() }))),
            express: pkg.get("express").is_some(),
        });
        let exponential = crate::exponential_ui_host::express_exponential(scope.clone());
        let ide = IdeHost::with_packages(ide_mode(cx), std::slice::from_ref(&pkg), Some(&theme), scope, cx);
        // VAPP-218: `app_navigate` replaces the request; deferred, since
        // the new screen re-opens the surface that is running the call.
        let view = cx.entity().downgrade();
        let navigate: eui_gpui::runtime::NavigateHook = Rc::new(move |target: &eui_gpui::runtime::HostNavigate, cx: &mut App| {
            let Some(view) = view.upgrade() else { return false };
            let (screen, params) = (target.screen.clone(), target.params.clone());
            cx.defer(move |cx| view.update(cx, |this, cx| this.request_screen(screen, params, cx)));
            true
        });
        ide.host.update(cx, |host, _| host.set_navigate(Some(navigate)));
        // #VAPP-324: the marked view's actions run through the engine
        // (a `ui.navigate` = the same screen request as `app_navigate`).
        if let (Some(app), Some((envelope, Some(_)))) = (self.app.as_ref(), self.shown_projection(cx)) {
            let view = cx.entity().downgrade();
            let navigate: crate::app_express::Navigate = Rc::new(move |screen, params, cx: &mut App| {
                // Deferred: it runs inside the host's update.
                if let Some(view) = view.upgrade() {
                    cx.defer(move |cx| view.update(cx, |this, cx| this.request_screen(screen, params, cx)));
                }
            });
            let hook = crate::app_express::hook(app.id.clone(), envelope, Some(navigate), exponential);
            ide.host.update(cx, |host, _| host.set_express_action(Some(hook)));
        }
        let surface_id = open_surface(&ide.host, &pkg, resolved.as_ref(), self.picked_template.as_deref(), None, cx);
        let observe = cx.observe(&ide.host, |_, _, cx| cx.notify());
        self.preview = Some(Preview { key, template, surface_id, ide, _observe: observe });
    }

    /// VAPP-176: leaving an EMPTY draft (no editor session) discards it.
    /// #EXP-1849 (apps.json `agentSlot`): the editor root IS the member's
    /// chat with the app's agent, persistent: leaving ends nothing.
    fn discard_empty_draft(&mut self, cx: &mut App) {
        // VAPP-242: leaving a run view ends nothing (and discards nothing).
        if self.run {
            return;
        }
        if !self.left {
            self.left = true;
            if let Some(app) = self.app.as_ref().filter(|app| is_draft(app.head_version)) {
                if self.live_root.is_none() && crate::session_data::my_editor_session(&app.id, cx).is_none() {
                    crate::apps_view::discard_draft(app.id.clone(), cx);
                }
            }
        }
    }

    /// The screens panel calls this when a navigation leaves the editor.
    pub(crate) fn leave(&mut self, cx: &mut gpui::Context<Self>) {
        self.discard_empty_draft(cx);
    }

    /// Preview version `number` (the preview's default clears it); its
    /// package loads on demand unless it rides on the row.
    fn pick_version(&mut self, number: i64, cx: &mut gpui::Context<Self>) {
        let Some(app) = self.app.clone() else { return };
        if number == self.default_shown(cx) {
            self.viewing = None;
            self.viewing_package = None;
            self.sync_preview(cx);
            cx.notify();
            return;
        }
        self.viewing = Some(number);
        self.viewing_package = None;
        self.sync_preview(cx);
        cx.notify();
        if number == app.head_version || number == app.published_version {
            return;
        }
        let Some(trpc) = crate::queries::trpc_client(cx) else { return };
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { api::apps::get_version(&trpc, &app.id, number) })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.viewing != Some(number) {
                    return;
                }
                match result {
                    Ok(output) => this.viewing_package = output.package,
                    Err(_) => this.viewing = None,
                }
                this.sync_preview(cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn clear_viewing(&mut self, cx: &mut gpui::Context<Self>) {
        self.viewing = None;
        self.viewing_package = None;
        self.sync_preview(cx);
        cx.notify();
    }

    /// Restore version `number` (a Versions row's button, or the viewing
    /// banner's) = a NEW head; the preview back on the head.
    fn restore(&mut self, number: i64, cx: &mut gpui::Context<Self>) {
        let Some(app) = self.app.clone() else { return };
        if self.restoring {
            return;
        }
        let Some(trpc) = crate::queries::trpc_client(cx) else {
            crate::action_error::failed_action("restore", "the version", None, cx);
            return;
        };
        self.restoring = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { api::apps::restore(&trpc, &app.id, number) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.restoring = false;
                match result {
                    Ok(output) => {
                        crate::toast::show_in_active_window(
                            crate::toast::Toast::info(domain::apps::restored_label(output.restored, output.version)),
                            cx,
                        );
                        this.clear_viewing(cx);
                    }
                    Err(err) => crate::action_error::failed_action_err("restore", "the version", &err, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// eApps V1 (#VAPP-210): PUBLISH version `number` (the header's button
    /// = the head, a Versions row's, the viewing banner's); the preview back
    /// on its default.
    fn publish(&mut self, number: i64, cx: &mut gpui::Context<Self>) {
        let Some(app) = self.app.clone() else { return };
        if self.publishing.is_some() {
            return;
        }
        let Some(trpc) = crate::queries::trpc_client(cx) else {
            crate::action_error::failed_action("publish", "the version", None, cx);
            return;
        };
        self.publishing = Some(number);
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { api::apps::publish(&trpc, &app.id, number) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.publishing = None;
                match result {
                    Ok(output) => {
                        crate::toast::show_in_active_window(
                            crate::toast::Toast::info(domain::apps::published_label(output.published)),
                            cx,
                        );
                        this.clear_viewing(cx);
                    }
                    Err(err) => crate::action_error::failed_action_err("publish", "the version", &err, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// #VAPP-256 (apps.json `rollbackCases`): a rollback past a migrated
    /// version asks first; every other publish goes through at once.
    fn request_publish(&mut self, number: i64, window: &mut Window, cx: &mut gpui::Context<Self>) {
        let published = self.app.as_ref().map(|app| app.versions().published).unwrap_or(0);
        let rows: Vec<(i64, Option<&str>)> =
            self.versions.iter().map(|v| (v.number.unwrap_or(0), v.migration_state.as_deref())).collect();
        if !domain::apps::rollback_warns(published, number, &rows) {
            self.publish(number, cx);
            return;
        }
        let this = cx.entity().downgrade();
        let label = domain::apps::publish_label(number);
        let spec = crate::native_dialog::AlertSpec::from_prompt(label.clone(), &crate::apps_view::rollback_prompt(number))
            .ok_label(label)
            .on_ok(move |_, cx| {
                let _ = this.update(cx, |this, cx| this.publish(number, cx));
                true
            });
        crate::native_dialog::open_alert(window, cx, spec);
    }

    /// #EXP-1732 THE header (session-screen.json, kind `app`): the app's
    /// glyph, the name + the version pill (web's order; VAPP-235: the outbox
    /// glyph while record writes wait) over the subtitle, Publish, THE `…`
    /// (#FEED-239 `sessionScreenMenu`, no gear); THE Tabs on the row.
    fn render_header(&self, app: &AppEntry, screen: &SessionScreen, cx: &mut gpui::Context<Self>) -> AnyElement {
        use crate::session_chat::{screen_header, screen_tabs, OnTabPick, ScreenHeader};
        // #EXP-2999: the words and the press read the same head.
        let head = app.head_version;
        let publish_label = self.can_write(cx).then(|| domain::apps::publish_draft_label(app.versions())).flatten();
        let show_publish = publish_label.is_some();
        // session-screen.json APP LEAD: the BoardGlyph IN the lead disc.
        let avatar =
            crate::agent_screen::header_disc(app.icon().with_size(px(HEADER_GLYPH_PX)).into_any_element(), cx);
        let muted = cx.theme().muted_foreground;
        let foreground = cx.theme().foreground;
        let title = h_flex()
            .min_w_0()
            .gap_2()
            .items_center()
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_2xl()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(foreground)
                    .child(SharedString::from(app.name.clone())),
            )
            .child(div().flex_shrink_0().child(version_pill("app-editor-version", app, cx)))
            // VAPP-235 (app-records.json `outbox`): while the running app has
            // record writes waiting to sync, the muted `ui-offline` glyph.
            .when_some(crate::app_outbox::pending_label_for(&app.id, cx), |row, label| {
                let tip = SharedString::from(label);
                row.child(
                    div()
                        .id("app-outbox-pending")
                        .flex_shrink_0()
                        .child(Icon::new(registry::UI_OFFLINE).size_4().text_color(muted))
                        .tooltip(move |window, cx| gpui_component::tooltip::Tooltip::new(tip.clone()).build(window, cx)),
                )
            })
            .into_any_element();
        let publish = publish_label.map(|label| {
            Button::new(SharedString::from(APPS.test_ids.publish.clone()))
                .primary()
                .web_sm()
                .cursor_pointer()
                .label(label)
                .loading(self.publishing == Some(head))
                .disabled(self.publishing.is_some())
                .on_click(cx.listener(move |this, _, _, cx| this.publish(head, cx)))
                .into_any_element()
        });
        let this = cx.entity().downgrade();
        let on_tab: OnTabPick = Rc::new(move |tab, _window, cx| {
            let _ = this.update(cx, |this, cx| this.set_tab(tab, cx));
        });
        let tabs = screen_tabs(cx.entity_id(), &screen.tabs, screen.active, on_tab);
        // #EXP-1732 (session-screen.json STATUS WORD): THE tree's word
        // (never dropped) · apps.json `editorHeader`'s DEVICE part (the
        // name, else `no device online`), in the word's TONE (amber while no
        // device is online).
        let root = self.editor_root(cx);
        let tree = root.as_ref().map(|root| crate::session_data::tree_of_root(&root.id, cx)).unwrap_or_default();
        // #FEED-257: the editor chat's waiting cards feed the word; the
        // needs-input line opens the waiting item in that chat.
        let chat = self
            .chat
            .as_ref()
            .and_then(|chat| chat.read(cx).chat_view().map(|(_, view)| view.clone()));
        let cards = chat.as_ref().map(|view| view.read(cx).waiting_cards()).unwrap_or_default();
        let asks = crate::session_chat::chat_screen_asks(&cards);
        let word = crate::session_chat::tree_status_word(root.as_ref(), &tree, &asks, cx);
        let on_subtitle = crate::session_chat::tree_waiting(root.as_ref(), &tree, &asks).and_then(|item| {
            let chat = chat.as_ref()?.downgrade();
            let this = cx.entity().downgrade();
            Some(Rc::new(move |window: &mut Window, cx: &mut App| {
                let _ = this.update(cx, |this, cx| this.set_tab(SessionScreenTab::Chat, cx));
                let _ = chat.update(cx, |chat, cx| chat.open_waiting_item(&item, &cards, window, cx));
            }) as crate::session_chat::OnPress)
        });
        let (subtitle, subtitle_color) = match self.editor_header.clone() {
            Some((_, device)) => {
                let offline = device == domain::apps::APPS.editor_header.copy.no_device_online;
                let tone = crate::session_chat::tone_color(domain::session_screen::session_screen_tone(&word, offline), cx);
                (domain::session_screen::session_screen_subtitle(Some(word.as_str()), Some(device.as_str()), None), Some(tone))
            }
            None => {
                let tone = crate::session_chat::tone_color(domain::session_screen::session_screen_tone(&word, false), cx);
                (crate::session_chat::screen_subtitle(root.as_ref(), &tree, None, &asks, cx), Some(tone))
            }
        };
        screen_header(
            ScreenHeader {
                avatar,
                title,
                subtitle,
                subtitle_color,
                on_subtitle,
                trailing: publish.into_iter().collect(),
                menu: self.render_menu(app, show_publish, cx),
                back: None,
                tabs,
            },
            cx,
        )
    }

    /// #FEED-239: the app's `…` = THE session screen menu (kind `app`, the
    /// IDE is wide: Publish stays its header button): Compact / New
    /// conversation SEND `menuSends` into the member's editor root, App
    /// settings open in the pane (every member; read-only unless they
    /// manage it), Export (an app with a version), Delete (its creator or an
    /// owner; it leaves for the team's home).
    fn render_menu(&self, app: &AppEntry, publish: bool, cx: &mut gpui::Context<Self>) -> Option<AnyElement> {
        use domain::session_screen::{session_screen_menu, SessionScreenMenuEntry, SessionScreenMenuInput};
        let me = crate::queries::active_account(cx).map(|account| account.user_id);
        let team_id = app.row.as_ref().and_then(|row| row.team_id.clone());
        let owner = team_id.as_deref().is_some_and(|team_id| crate::settings::is_owner(cx, team_id));
        let team_member = team_id.as_deref().is_some_and(|team_id| crate::settings::is_member(cx, team_id));
        let manage = crate::apps_view::can_manage(app, me.as_deref(), owner);
        // Compact / New go into the member's editor root: none before it.
        let root = self.editor_root(cx).map(|root| root.id);
        let entries = session_screen_menu(SessionScreenMenuInput {
            kind: SessionScreenKind::App.as_str(),
            phone: false,
            member: team_member && root.is_some(),
            // #EXP-1834: an app never links issues.
            link_issue: false,
            settings: team_member,
            publish,
            export: app.head_version > 0,
            delete: manage,
        });
        let (app_id, name) = (app.id.clone(), app.name.clone());
        let this = cx.entity().downgrade();
        let on_entry: crate::chat_actions::OnMenuEntry = Rc::new(move |entry, window, cx| {
            let sends = &SESSION_SCREEN.menu_sends;
            match entry {
                SessionScreenMenuEntry::Compact | SessionScreenMenuEntry::NewConversation => {
                    let line = if entry == SessionScreenMenuEntry::Compact { &sends.compact } else { &sends.new_conversation };
                    if let Some(root) = root.as_deref() {
                        crate::chat_actions::send_text(root, line, cx);
                    }
                }
                SessionScreenMenuEntry::Settings => {
                    let _ = this.update(cx, |this, cx| {
                        this.settings_open = true;
                        cx.notify();
                    });
                }
                SessionScreenMenuEntry::Export => crate::app_export_dialog::open(window, cx, app_id.clone(), false),
                SessionScreenMenuEntry::Delete => crate::apps_view::confirm_delete(
                    app_id.clone(),
                    name.clone(),
                    // VAPP-242: the delete leaves for the team's home.
                    |window, cx| crate::navigation::navigate(window, cx, Screen::Home),
                    window,
                    cx,
                ),
                // #EXP-1834: `link_issue: false` above, never listed here.
                SessionScreenMenuEntry::LinkIssue
                | SessionScreenMenuEntry::Publish
                | SessionScreenMenuEntry::Details
                | SessionScreenMenuEntry::Separator => {}
            }
        });
        crate::chat_actions::screen_menu_button(
            !entries.is_empty(),
            move |menu, _window, _cx| {
                crate::chat_actions::screen_menu_items(menu, SessionScreenKind::App.as_str(), &entries, on_entry.clone())
            },
            cx,
        )
    }

    fn render_chat(&self, chat: &Entity<crate::agent_screen::AgentScreenView>) -> AnyElement {
        div()
            .id(SharedString::from(APPS.test_ids.chat.clone()))
            .size_full()
            .min_h_0()
            .child(chat.clone())
            .into_any_element()
    }

    /// VAPP-179: the preview toolbar (testId `previewToolbar`): the frame's
    /// genUI Tabs at the start; at the end, only when the shown
    /// package has more than one template, the template picker.
    fn render_preview_toolbar(&self, cx: &mut gpui::Context<Self>) -> AnyElement {
        let headers = PreviewFrame::all().iter().map(|frame| TabHeader::new(frame.as_str(), frame.label())).collect();
        let this = cx.entity().downgrade();
        let on_event = GenuiTabs::on_change(move |value, _, cx| {
            if let Some(frame) = PreviewFrame::parse(&value) {
                let _ = this.update(cx, |this, cx| this.set_frame(frame, cx));
            }
        });
        let frame_tabs = GenuiTabs::new(format!("preview-frame-{}", cx.entity_id()), APPS.test_ids.preview_frame.clone(), headers, self.frame.as_str(), on_event).render();
        let pkg = self.shown_package(cx);
        let templates = preview_templates(pkg.as_ref());
        // VAPP-218: with screens the screens ARE the picker.
        let has_screens = pkg.as_ref().is_some_and(|pkg| !package_screens(pkg).is_empty());
        let picker = (templates.len() > 1 && !has_screens).then(|| {
            let current = preview_template(pkg.as_ref(), self.picked_template.as_deref()).unwrap_or_default();
            let view = cx.entity().downgrade();
            Button::new(SharedString::from(APPS.test_ids.preview_template.clone()))
                .accessibility_label(current.clone())
                .outline()
                .web_sm()
                .cursor_pointer()
                .child(div().min_w_0().truncate().child(current.clone()))
                .child(Icon::new(registry::UI_CHEVRON_DOWN).size(px(14.)).text_color(cx.theme().muted_foreground))
                .pointer_menu(move |mut menu, _window, _cx| {
                    menu = crate::pickers::single_select_menu(menu);
                    for id in &templates {
                        let view = view.clone();
                        let value = id.clone();
                        menu = menu.item(
                            crate::controls::pointer_label_item(id.clone(), false)
                                .checked(*id == current)
                                .on_click(move |_, _, cx| {
                                    let value = value.clone();
                                    let _ = view.update(cx, |this, cx| this.pick_template(value, cx));
                                }),
                        );
                    }
                    menu
                })
        });
        // VAPP-198: Run as (owners with another member), after the frame.
        let run_as_picker = self.run_as_choices(cx).map(|choices| {
            let current = self.run_as.clone().unwrap_or_default();
            let label = choices.iter().find(|o| o.value == current).map(|o| o.label.clone()).unwrap_or_default();
            let view = cx.entity().downgrade();
            Button::new(SharedString::from(APPS.test_ids.preview_run_as.clone()))
                .accessibility_label(label.clone())
                .outline()
                .web_sm()
                .cursor_pointer()
                .child(div().min_w_0().truncate().child(label))
                .child(Icon::new(registry::UI_CHEVRON_DOWN).size(px(14.)).text_color(cx.theme().muted_foreground))
                .pointer_menu(move |mut menu, _window, _cx| {
                    menu = crate::pickers::single_select_menu(menu);
                    for option in &choices {
                        let view = view.clone();
                        let value = option.value.clone();
                        menu = menu.item(
                            crate::controls::pointer_label_item(option.label.clone(), false)
                                .checked(option.value == current)
                                .on_click(move |_, _, cx| {
                                    let value = value.clone();
                                    let _ = view.update(cx, |this, cx| this.pick_run_as(Some(value).filter(|v| !v.is_empty()), cx));
                                }),
                        );
                    }
                    menu
                })
        });
        h_flex()
            .id(SharedString::from(APPS.test_ids.preview_toolbar.clone()))
            .flex_shrink_0()
            .w_full()
            .items_center()
            .gap_2()
            .child(div().flex_shrink_0().child(frame_tabs))
            .children(run_as_picker)
            .child(div().flex_1())
            .children(picker)
            .into_any_element()
    }

    /// VAPP-218 (apps.json `screens`): the shell of the shown package's
    /// screens (`screen_shell`: the Phone frame = the bar), testId
    /// `previewScreens`: the sidebar-rows compact rows in a `sidebarWidth`
    /// column, or the phone tab bar; the shown screen active. `None` = no
    /// screens (or nothing painted yet).
    fn render_screens(&self, preview_empty: bool, cx: &mut gpui::Context<Self>) -> Option<(ScreenShell, AnyElement)> {
        if preview_empty {
            return None;
        }
        let pkg = self.shown_package(cx)?;
        // #EXP-1674: the navigation's screens; a `nav: false` one opens by link.
        let screens: Vec<(String, String, Option<String>)> = nav_screens(&pkg)
            .into_iter()
            .map(|s| {
                let text = |key: &str| s.get(key).and_then(Value::as_str).map(str::to_string);
                (text("template").unwrap_or_default(), text("title").unwrap_or_default(), text("icon"))
            })
            .collect();
        let shell = screen_shell(screens.len(), self.frame == PreviewFrame::Phone)?;
        let shown = self.resolved_screen(&pkg).map(|r| r.screen).unwrap_or_default();
        let id = SharedString::from("previewScreens");
        let nav = match shell {
            ScreenShell::Sidebar => v_flex()
                .id(id)
                .w(px(APPS.screens.sidebar_width))
                .flex_shrink_0()
                .h_full()
                .p_2()
                .gap_1()
                .children(screens.into_iter().map(|(template, title, icon)| {
                    let lead = Icon::new(screen_icon(icon.as_deref()))
                        .with_size(gpui_component::Size::Medium)
                        .flex_shrink_0()
                        .into_any_element();
                    let active = template == shown;
                    crate::sidebar::rail_row_lead(SharedString::from(format!("preview-screen-{template}")), lead, title, active, None, cx)
                        .on_click(cx.listener(move |this, _: &gpui::ClickEvent, _, cx| {
                            this.request_screen(template.clone(), serde_json::Map::new(), cx)
                        }))
                }))
                .into_any_element(),
            ScreenShell::Bar => h_flex()
                .id(id)
                .flex_shrink_0()
                .w_full()
                .p_2()
                // #EXP-2003: the capsule spans the frame like the phones' own
                // bar (iOS `frame(maxWidth: .infinity)`, Android
                // `fillMaxWidth`, web `flex-1`); each tab starts at its
                // label's width and the tabs share the rest evenly (web
                // `flex-auto`). #EXP-1874: a frame narrower than its tabs
                // squeezes them; the bar never leaves the frame.
                .child(crate::phone_bar::capsule().flex_1().min_w_0().children(screens.into_iter().map(
                    |(template, title, icon)| {
                        let selected = template == shown;
                        crate::phone_bar::screen_tab(screen_icon(icon.as_deref()), title, selected, cx)
                            .flex_auto()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .id(SharedString::from(format!("preview-screen-{template}")))
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _: &gpui::ClickEvent, _, cx| {
                                this.request_screen(template.clone(), serde_json::Map::new(), cx)
                            }))
                    },
                )))
                .into_any_element(),
        };
        Some((shell, nav))
    }

    fn render_preview(&self, window: &Window, cx: &mut gpui::Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let can_write = self.can_write(cx);
        let (head, published) = self.app.as_ref().map_or((0, 0), |app| (app.head_version, app.published_version));
        // #EXP-2999: which version and the way back, then what can be done with it.
        let banner = self.viewing.map(|number| {
            let publish = (can_write && number != published).then(|| {
                // #EXP-2429: outline; the header's Publish is the one primary.
                Button::new("app-viewing-publish")
                    .outline()
                    .web_sm()
                    .cursor_pointer()
                    .label(domain::apps::publish_label(number))
                    .loading(self.publishing == Some(number))
                    .disabled(self.publishing.is_some())
                    .on_click(cx.listener(move |this, _, window, cx| this.request_publish(number, window, cx)))
            });
            let restore = (can_write && number != head).then(|| {
                Button::new("app-restore")
                    .outline()
                    .web_sm()
                    .cursor_pointer()
                    .label(domain::apps::restore_label(number))
                    .loading(self.restoring)
                    .on_click(cx.listener(move |this, _, _, cx| this.restore(number, cx)))
            });
            let actions = (publish.is_some() || restore.is_some())
                .then(|| h_flex().flex_wrap().items_center().gap_2().children(publish).children(restore));
            v_flex()
                .id(SharedString::from(APPS.test_ids.viewing.clone()))
                .gap_2()
                .rounded_md()
                .border_1()
                .border_color(theme.border)
                .px_3()
                .py_2()
                .text_sm()
                .child(
                    h_flex()
                        .items_center()
                        .gap_2()
                        .child(Icon::new(registry::UI_HISTORY).size_4().flex_shrink_0().text_color(theme.muted_foreground))
                        .child(div().flex_1().min_w_0().truncate().font_weight(FontWeight::MEDIUM).child(viewing_label(number)))
                        .child(
                            Button::new(SharedString::from(APPS.test_ids.exit_preview.clone()))
                                .ghost()
                                .web_sm()
                                .cursor_pointer()
                                .label(APPS.copy.exit_preview.clone())
                                .on_click(cx.listener(|this, _, _, cx| this.clear_viewing(cx))),
                        ),
                )
                .children(actions)
        });
        let frame = self.render_surface(true, window, cx);
        v_flex()
            .size_full()
            .min_h_0()
            .gap_3()
            .p_4()
            .child(self.render_preview_toolbar(cx))
            .children(banner)
            .child(frame_row(frame, self.frame == PreviewFrame::Phone, window, cx))
            .into_any_element()
    }

    /// The preview's surface pane: the HostBanner + the surface (scrolling,
    /// `preview.padding` inside) with the screens shell. `framed` = the
    /// editor's frame (border, radius, the Phone width); VAPP-242 unframed =
    /// THE RUN VIEW, edge to edge, its empty state `copy.runEmpty` with the
    /// app glyph.
    fn render_surface(&self, framed: bool, window: &Window, cx: &mut gpui::Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let host = self.preview.as_ref().map(|preview| preview.ide.host.read(cx));
        // The catalog-update banner (the web's `HostBanner`); a local host
        // has no transport, so no offline state.
        let host_banner = host.and_then(|host| host.unsupported_catalog()).map(|_| {
            let amber = theme::tokens::YELLOW.to_hsla();
            div()
                .rounded_md()
                .border_1()
                .border_color(amber.opacity(0.4))
                .bg(amber.opacity(0.1))
                .px_3()
                .py_2()
                .text_sm()
                .text_color(amber)
                .child("This surface needs a newer Exponential. Update the app to show it.")
        });
        // VAPP-230 (the web's `HostBanner`, first; upstream.json `binding`
        // ONE LOOK): one amber notice per upstream a binding reads without
        // the viewer's connection (the shell's offline banner's tone and
        // `ui-warning`), its ghost `Connect` opening Settings › MCP.
        let upstream_banners = self.preview.as_ref().map(|p| p.ide.upstream_banners()).unwrap_or_default();
        let host_banner = if upstream_banners.is_empty() {
            host_banner.map(IntoElement::into_any_element)
        } else {
            Some(
                v_flex()
                    .gap_2()
                    .children(upstream_banners.into_iter().enumerate().map(|(i, banner)| {
                        let connect = banner.connect;
                        h_flex()
                            .id(("exponential-ui-upstream-connect", i))
                            .w_full()
                            .items_center()
                            .gap_2()
                            .rounded_md()
                            .border_1()
                            .border_color(theme.warning.opacity(0.4))
                            .px_3()
                            .py_1()
                            .bg(theme.warning.opacity(0.10))
                            .text_color(theme.warning)
                            .child(Icon::new(registry::UI_WARNING).size_4().text_color(theme.warning))
                            .child(div().flex_1().text_sm().child(banner.text))
                            .when(connect, |row| row.child(
                                Button::new(("app-upstream-connect", i))
                                    .ghost()
                                    .small()
                                    .cursor_pointer()
                                    .text_color(theme.warning)
                                    .label(api::apps::upstream_binding::CONNECT)
                                    .on_click(|_, window, cx| {
                                        crate::navigation::navigate(window, cx, crate::navigation::Screen::Settings);
                                        crate::sidebar::select_settings_section(
                                            window,
                                            cx,
                                            crate::settings::SettingsSection::Mcp,
                                        );
                                    }),
                            ))
                    }))
                    .into_any_element(),
            )
        };
        let surface = self.preview.as_ref().and_then(|preview| preview.ide.host.read(cx).surface(&preview.surface_id));
        // EXP-1557 (web parity): `No version yet` is CENTRED in the frame,
        // so it fills the frame itself (a scroll pane's content has no
        // height to centre in).
        // #VAPP-251: a preview exists and its host holds no surface = the host
        // refused the package (its issues are in the log): `copy.needsUpdate`.
        let has_preview = self.preview.is_some();
        let needs_update = surface_state(has_preview, has_preview, surface.is_some()) == SurfaceState::NeedsUpdate;
        let preview_empty = surface.is_none() && (needs_update || self.viewing.is_none());
        let frame_body = match surface {
            Some(surface) => v_flex().w_full().gap_3().children(host_banner).child(surface).into_any_element(),
            None if !needs_update && self.viewing.is_some() => div().into_any_element(),
            None => div()
                .flex_1()
                .w_full()
                .min_h(px(192.))
                .flex()
                .items_center()
                .justify_center()
                // A sized cell: the state's own `w_full` + `max_w` + `mx_auto`
                // lands at the row's end in a flex row wider than its cap.
                .child(div().w(px(448.)).max_w_full().child(if needs_update {
                    let glyph = self.app.as_ref().map_or_else(|| Icon::new(registry::NAV_APPS), AppEntry::icon);
                    // #EXP-2999: the editor names the version it could not paint.
                    let title = match self.app.as_ref().filter(|_| framed) {
                        Some(app) => domain::apps::needs_update_label(domain::apps::shown_version(app.versions(), self.editing(cx), self.viewing)),
                        None => APPS.copy.needs_update.clone(),
                    };
                    crate::controls::empty_state(glyph, title, None, cx)
                } else if framed {
                    crate::controls::empty_state(
                        Icon::new(registry::NAV_APPS),
                        APPS.copy.preview_empty.clone(),
                        None,
                        cx,
                    )
                } else {
                    // VAPP-242: never published = `copy.runEmpty`, the app glyph.
                    let glyph = self.app.as_ref().map_or_else(|| Icon::new(registry::NAV_APPS), AppEntry::icon);
                    crate::controls::empty_state(glyph, APPS.copy.run_empty.clone(), None, cx)
                }))
                .into_any_element(),
        };
        let frame = div()
            .id(SharedString::from(if framed { APPS.test_ids.preview.clone() } else { APPS.test_ids.run.clone() }))
            .relative()
            .flex()
            .flex_col()
            .h_full()
            .min_h_0()
            .bg(theme.background)
            .map(|frame| {
                if !framed {
                    // VAPP-242: edge to edge, no frame of its own. gpui's content
                    // mask is rectangular and a child paints over its parent's
                    // border, so the fill keeps the cutout panel's arc and stroke
                    // (shell.rs, the panel), or it squares the panel off.
                    return frame
                        .size_full()
                        .min_w_0()
                        .rounded(px(theme::tokens::radius::LG))
                        .border_1()
                        .border_color(theme::tokens::glass::STROKE_CARD.to_hsla());
                }
                let frame = match self.frame.width() {
                    // VAPP-179: Phone = `phoneWidth` px, centred (never wider
                    // than the pane); no flex_1 here, its 0 basis would win
                    // over the width in the row.
                    Some(width) => frame.w(px(width)).max_w_full(),
                    None => frame.flex_1().min_w_0(),
                };
                frame.rounded(px(APPS.preview.radius)).border_1().border_color(theme.border)
            });
        let content = if preview_empty {
            frame_body
        } else {
            crate::scroll_pane::v_scroll_pane(
                "app-preview-scroll",
                &self.preview_scroll,
                div()
                    .w_full()
                    .p(px(APPS.preview.padding))
                    .child(frame_body)
                    // #EXP-1860: the last row scrolls clear of the Assistant FAB.
                    .child(crate::assistant_fab::page_end(window, cx)),
            )
            .into_any_element()
        };
        // VAPP-218: the package's screens, painted by the host in the frame.
        let frame = match self.render_screens(preview_empty, cx) {
            Some((ScreenShell::Sidebar, nav)) => frame.flex_row().child(nav).child(div().w(px(1.)).h_full().flex_shrink_0().bg(theme.border)).child(
                div().flex_1().min_w_0().h_full().min_h_0().flex().flex_col().child(content),
            ),
            Some((ScreenShell::Bar, nav)) => frame.child(content).child(nav),
            None => frame.child(content),
        };
        frame.into_any_element()
    }
}

/// The preview frame's row: a flex parent so the frame keeps its height
/// (flex_1) and centres at the Phone width. #EXP-1874: the Phone frame's row
/// is THE pinned foot (`assistant_fab::foot`), so the frame centres in what
/// the Assistant FAB's corner leaves of the pane and its tab bar never sits
/// under the circle; the Desktop frame fills the pane.
pub(crate) fn frame_row(frame: AnyElement, phone: bool, window: &Window, cx: &gpui::App) -> gpui::Div {
    let row = if phone { crate::assistant_fab::foot("app-preview-frame", px(0.), window, cx) } else { div().w_full() };
    row.flex().flex_row().flex_1().min_h_0().items_stretch().justify_center().child(frame)
}

impl AppScreenView {
    /// VAPP-177: the Versions tab (web `VersionsTab`): ONE grouped list,
    /// newest first; a row = the `v{n}` pill + the note (`No note` muted)
    /// over a muted `who · relative time`; trailing: the head row's
    /// `Current` badge, every other row's Preview (ghost) + Restore
    /// (outline). None yet = the list-size EmptyState.
    fn render_versions(&self, window: &Window, cx: &mut gpui::Context<Self>) -> AnyElement {
        let copy = &APPS.copy;
        let pointers = self.app.as_ref().map(AppEntry::versions).unwrap_or(domain::apps::AppVersions { head: 0, published: 0 });
        let can_write = self.can_write(cx);
        let body = if self.versions.is_empty() {
            crate::controls::empty_state_list(Icon::new(registry::UI_HISTORY), copy.versions_empty.clone(), cx)
                .into_any_element()
        } else {
            let muted = cx.theme().muted_foreground;
            let users = Store::try_global(cx).map(|store| store.collections().users.clone());
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs() as i64)
                .unwrap_or(0);
            let rows: Vec<gpui::Div> = self
                .versions
                .iter()
                .map(|version| {
                    let number = version.number.unwrap_or(0);
                    let author = version
                        .created_by
                        .as_deref()
                        .and_then(|id| users.as_ref()?.read(cx).get(id)?.name.clone());
                    let who = author.unwrap_or_else(|| copy.by_agent.clone());
                    let when = version
                        .created_at
                        .as_deref()
                        .map(|at| crate::comments::relative_time(at, now))
                        .unwrap_or_default();
                    let caption = if when.is_empty() { who } else { format!("{who} · {when}") };
                    // eApps R8 (apps.json `migrationCases`): the record sweep's line.
                    let caption = match domain::apps::version_migration(version.migration_state.as_deref(), version.migration_total.unwrap_or(0), version.migration_done.unwrap_or(0), version.migration_error.as_deref()) {
                        Some(line) => format!("{caption} · {line}"),
                        None => caption,
                    };
                    let note = version.note.as_deref().map(str::trim).filter(|note| !note.is_empty());
                    // eApps V1 (`versionRow`): Published | Current + Publish | Preview + Publish.
                    let kind = version_row(pointers, number);
                    let trailing = if kind == VersionRowKind::Published {
                        crate::surface::glass_pill(
                            ("app-version-published", number as usize),
                            crate::surface::PillSize::Sm,
                            crate::surface::PillMode::Readonly,
                            cx,
                        )
                        .child(copy.published.clone())
                        .into_any_element()
                    } else {
                        h_flex()
                            .flex_shrink_0()
                            .items_center()
                            .gap_2()
                            .map(|row| {
                                if kind == VersionRowKind::Head {
                                    row.child(
                                        crate::surface::glass_pill(
                                            ("app-version-head", number as usize),
                                            crate::surface::PillSize::Sm,
                                            crate::surface::PillMode::Readonly,
                                            cx,
                                        )
                                        .child(copy.head.clone()),
                                    )
                                } else {
                                    row.child(
                                        Button::new(SharedString::from(format!("{}-{number}", APPS.test_ids.version_preview)))
                                            .ghost()
                                            .web_sm()
                                            .cursor_pointer()
                                            .label(copy.preview.clone())
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.pick_version(number, cx);
                                                this.set_tab(SessionScreenTab::Preview, cx);
                                            })),
                                    )
                                }
                            })
                            .when(can_write, |row| {
                                row.child(
                                    Button::new(SharedString::from(format!("{}-{number}", APPS.test_ids.version_publish)))
                                        .outline()
                                        .web_sm()
                                        .cursor_pointer()
                                        .label(domain::apps::publish_label(number))
                                        .loading(self.publishing == Some(number))
                                        .disabled(self.publishing.is_some())
                                        .on_click(cx.listener(move |this, _, window, cx| this.request_publish(number, window, cx))),
                                )
                            })
                            .into_any_element()
                    };
                    crate::surface::glass_row_shell().child(
                        h_flex()
                            .id(SharedString::from(format!("{}-{number}", APPS.test_ids.version_row)))
                            .flex_1()
                            .min_w_0()
                            .items_center()
                            .gap_3()
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .gap_0p5()
                                    .child(
                                        h_flex()
                                            .min_w_0()
                                            .items_center()
                                            .gap_2()
                                            .text_sm()
                                            .child(
                                                crate::surface::glass_pill(
                                                    ("app-version-pill", number as usize),
                                                    crate::surface::PillSize::Sm,
                                                    crate::surface::PillMode::Readonly,
                                                    cx,
                                                )
                                                .flex_shrink_0()
                                                .child(version_label(number)),
                                            )
                                            .child(match note {
                                                Some(note) => div()
                                                    .min_w_0()
                                                    .truncate()
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .child(note.to_string()),
                                                None => div()
                                                    .min_w_0()
                                                    .truncate()
                                                    .text_color(muted)
                                                    .child(copy.no_note.clone()),
                                            }),
                                    )
                                    .child(div().min_w_0().truncate().text_xs().text_color(muted).child(caption)),
                            )
                            .child(trailing),
                    )
                })
                .collect();
            crate::surface::glass_group_rows(rows).into_any_element()
        };
        crate::scroll_pane::v_scroll_pane(
            "app-versions-scroll",
            &self.versions_scroll,
            div()
                .id(SharedString::from(APPS.test_ids.versions.clone()))
                .w_full()
                .p_4()
                .child(body)
                .child(crate::assistant_fab::page_end(window, cx)),
        )
        .into_any_element()
    }

    /// VAPP-177 / #EXP-1732: the `…`'s App settings: the settings column (≤
    /// `editorTabs.settingsMaxWidth`, left-aligned), scrollable.
    fn render_settings(&self, window: &Window, cx: &App) -> AnyElement {
        let Some(settings) = self.settings.clone() else {
            return div().into_any_element();
        };
        crate::scroll_pane::v_scroll_pane(
            "app-settings-scroll",
            &self.settings_scroll,
            div().w_full().px_6().py_4().child(settings).child(crate::assistant_fab::page_end(window, cx)),
        )
        .into_any_element()
    }

    /// #EXP-1850: the Events tab: the column (≤ `editorTabs.settingsMaxWidth`,
    /// left-aligned), scrollable, like the settings.
    fn render_events(&self, window: &Window, cx: &App) -> AnyElement {
        let Some(events) = self.events.clone() else {
            return div().into_any_element();
        };
        crate::scroll_pane::v_scroll_pane(
            "app-events-scroll",
            &self.events_scroll,
            // #EXP-1860: Recent runs' last status clears the Assistant FAB.
            div().w_full().px_6().py_4().child(events).child(crate::assistant_fab::page_end(window, cx)),
        )
        .into_any_element()
    }

    /// The pane: the settings (THE `…`'s App settings, #EXP-2295 its pushed
    /// page), else the active tab's body (the Preview beside the chat).
    fn render_tab(&mut self, screen: &SessionScreen, window: &Window, cx: &mut gpui::Context<Self>) -> AnyElement {
        if screen.open == Some(SessionScreenOpen::Settings) {
            return self.render_settings(window, cx);
        }
        match screen.active {
            SessionScreenTab::Versions => self.render_versions(window, cx),
            SessionScreenTab::Data => self
                .data
                .clone()
                .map(|data| v_flex().size_full().min_h_0().child(data).into_any_element())
                .unwrap_or_else(|| div().into_any_element()),
            SessionScreenTab::Preview => self.render_preview(window, cx),
            SessionScreenTab::Events => self.render_events(window, cx),
            _ => div().flex_1().into_any_element(),
        }
    }
}

impl Render for AppScreenView {
    fn render(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) -> impl IntoElement {
        let _span = tracing::trace_span!("render", view = "AppScreenView").entered();
        let _ = window;
        let Some(app) = self.app.clone() else {
            let ready = Store::try_global(cx).is_some_and(|store| store.collections().apps.read(cx).is_ready());
            if ready {
                return v_flex()
                    .size_full()
                    .items_center()
                    .justify_center()
                    .child(crate::controls::empty_state(
                        Icon::new(registry::NAV_APPS),
                        "Not found",
                        None,
                        cx,
                    ))
                    .into_any_element();
            }
            // Skeletons, never "Loading…" (feedback-states.json).
            return v_flex()
                .size_full()
                .px_6()
                .pt_6()
                .child(crate::feedback::skeleton_rows("app-loading", 3, 36., cx))
                .into_any_element();
        };
        // VAPP-242: THE RUN VIEW = the surface pane alone, full screen.
        if self.run {
            if crate::tab_probe::awaiting() && self.preview.as_ref().is_some_and(|preview| preview.ide.host.read(cx).surface(&preview.surface_id).is_some()) {
                crate::tab_probe::content("app", window);
            }
            return self.render_surface(false, window, cx);
        }
        // #EXP-2295 (session-screen.json LAYOUT): only the Preview keeps the
        // chat beside it; Data, Events, Versions are whole pages and the
        // settings a pushed settings-style page. The chat is built with the
        // app (refresh): the tab alone until then.
        let screen = self.screen();
        let (header, body) = match (self.chat.clone(), screen.layout) {
            (_, SessionScreenLayout::Item) => {
                let pane = self.render_tab(&screen, window, cx);
                let label = domain::session_screen::session_screen_menu_label(
                    "app",
                    domain::session_screen::SessionScreenMenuEntry::Settings,
                );
                let this = cx.entity().downgrade();
                let on_back: crate::session_chat::OnPress = Rc::new(move |_window, cx| {
                    let _ = this.update(cx, |this, cx| {
                        let tab = this.tab;
                        this.set_tab(tab, cx);
                    });
                });
                (crate::session_chat::item_header(&app.name, Some(&label), on_back, cx), crate::session_chat::screen_page(pane))
            }
            (Some(chat), SessionScreenLayout::Chat) => (
                self.render_header(&app, &screen, cx),
                v_flex().flex_1().min_h_0().w_full().child(self.render_chat(&chat)).into_any_element(),
            ),
            (Some(chat), SessionScreenLayout::Beside) => {
                let pane = self.render_tab(&screen, window, cx);
                (self.render_header(&app, &screen, cx), crate::session_chat::screen_beside(self.render_chat(&chat), pane, cx))
            }
            _ => {
                let pane = self.render_tab(&screen, window, cx);
                (self.render_header(&app, &screen, cx), crate::session_chat::screen_page(pane))
            }
        };
        v_flex()
            .id(SharedString::from(APPS.test_ids.editor.clone()))
            .size_full()
            .min_h_0()
            .overflow_hidden()
            .child(header)
            .child(body)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use domain::apps::editor_tab;

    #[test]
    fn the_preview_applies_the_first_template_of_the_package() {
        let pkg: Value = serde_json::from_str(crate::exponential_ui_host::DEVICES_PACKAGE_JSON).unwrap();
        let message = apply_template_message(&pkg, None, "app#1").expect("the Devices package has a template");
        assert_eq!(message["applyTemplate"]["surfaceId"], "app#1");
        assert_eq!(message["applyTemplate"]["templateId"], "devices");
        assert_eq!(message["applyTemplate"]["packageId"], "exponential.devices");
        assert!(apply_template_message(&json!({"id": "x", "templates": {}}), None, "app#1").is_none());
    }

    /// VAPP-179: the picked template while the package has it, else the
    /// first of the SORTED ids (`templateCases`).
    #[test]
    fn the_preview_applies_the_picked_template() {
        let pkg = json!({"id": "x", "templates": {"week": {}, "dashboard": {}, "month": {}}});
        let id = |picked| apply_template_message(&pkg, picked, "app#1").unwrap()["applyTemplate"]["templateId"].clone();
        assert_eq!(id(None), "dashboard");
        assert_eq!(id(Some("week")), "week");
        assert_eq!(id(Some("missing")), "dashboard");
    }

    /// VAPP-218: a screen opens its template with `{params}`; a request
    /// the package lacks falls back to the first screen; icons by eUI name.
    #[test]
    fn the_preview_applies_the_requested_screen() {
        // P2: the samples are signed app FILES; the package rides under `package`.
        let file: Value = serde_json::from_str(include_str!("../../../../../samples/apps/crm.app.json")).unwrap();
        let pkg = file.get("package").cloned().unwrap_or(file);
        let params = json!({"q": "acme"});
        let screen = resolve_screen(&pkg, Some("companies"), Some(&params)).unwrap();
        let message = apply_screen_message(&pkg, &screen, "app#1");
        assert_eq!(message["applyTemplate"]["templateId"], "companies");
        assert_eq!(message["applyTemplate"]["data"], json!({"params": {"q": "acme"}}));
        assert_eq!(resolve_screen(&pkg, Some("gone"), None).unwrap().screen, "pipeline");
        assert_eq!(screen_shell(nav_screens(&pkg).len(), true), Some(ScreenShell::Bar));
        // `ui-icon-placeholder` = CircleDashed (ExpIcon has no PartialEq).
        assert!(matches!(screen_icon(None), crate::icons::ExpIcon::CircleDashed));
        assert!(matches!(screen_icon(Some("no-such-icon")), crate::icons::ExpIcon::CircleDashed));
        assert!(!matches!(screen_icon(Some("users")), crate::icons::ExpIcon::CircleDashed));
    }

    #[test]
    fn a_dev_app_spec_names_its_tab() {
        assert_eq!(split_app_spec("working-hours:versions"), ("working-hours", Some("versions"), None));
        assert_eq!(split_app_spec("working-hours"), ("working-hours", None, None));
        // An unknown or phone-only tab = the default (`editorTabCases`).
        assert_eq!(editor_tab(Some("chat"), false).0, EditorTab::Preview);
        assert_eq!(editor_tab(Some("settings"), false).0, EditorTab::Settings);
        // VAPP-178: `app:<slug>:data` opens the Data tab.
        assert_eq!(split_app_spec("working-hours:data"), ("working-hours", Some("data"), None));
        assert_eq!(editor_tab(Some("data"), false).0, EditorTab::Data);
        // #EXP-1732: on THE session screen: Preview by default, Chat is a
        // tab, Settings is the `…`'s App settings (over Preview).
        assert_eq!(requested_tab(None), (SessionScreenTab::Preview, false));
        assert_eq!(requested_tab(Some("chat")), (SessionScreenTab::Chat, false));
        assert_eq!(requested_tab(Some("data")), (SessionScreenTab::Data, false));
        assert_eq!(requested_tab(Some("events")), (SessionScreenTab::Events, false));
        assert_eq!(requested_tab(Some("versions")), (SessionScreenTab::Versions, false));
        assert_eq!(requested_tab(Some("settings")), (SessionScreenTab::Preview, true));
    }

    /// VAPP-179: `app:<slug>:<tab>:<frame>` (the catalog's
    /// `app-preview-phone` drive = `app:team-dashboard:preview:phone`).
    #[test]
    fn a_dev_app_spec_names_its_frame() {
        let (app, tab, frame) = split_app_spec("team-dashboard:preview:phone");
        assert_eq!((app, tab, frame), ("team-dashboard", Some("preview"), Some("phone")));
        assert_eq!(editor_tab(tab, false).0, EditorTab::Preview);
        assert_eq!(frame.and_then(PreviewFrame::parse), Some(PreviewFrame::Phone));
        assert_eq!(PreviewFrame::default_frame(), PreviewFrame::Desktop);
        assert_eq!(PreviewFrame::parse("tablet"), None);
    }

    /// The seeded Team dashboard package (the app catalog's Stack, Grid,
    /// Card, Progress, Chart, List) installs and paints a surface.
    #[gpui::test]
    fn a_team_package_installs_and_applies(cx: &mut gpui::TestAppContext) {
        cx.update(gpui_component::init);
        let pkg: Value = serde_json::from_str(include_str!("app_screen.test-package.json")).unwrap();
        let ide = cx.update(|cx| IdeHost::with_packages(Mode::Dark, std::slice::from_ref(&pkg), None, None, cx));
        let host = ide.host.clone();
        let issues = host.update(cx, |host, cx| {
            let ops = host.receive_trusted(&apply_template_message(&pkg, None, "app#1").unwrap(), cx);
            (ops.len(), format!("{:?}", host.issues()))
        });
        cx.run_until_parked();
        let surface = host.read_with(cx, |host, _| host.surface("app#1"));
        assert!(surface.is_some(), "no surface; ops/issues: {issues:?}");
        drop((surface, host));
        cx.update(|_| drop(ide));
        cx.run_until_parked();
    }

    /// Round 9 §1.4: every re-open mints, and the old surface goes only once
    /// the new one exists, so navigating twice paints the second screen.
    #[gpui::test]
    fn navigating_twice_paints_the_second_screen(cx: &mut gpui::TestAppContext) {
        cx.update(gpui_component::init);
        let pkg: Value = serde_json::from_str(include_str!("app_screen.test-package.json")).unwrap();
        let ide = cx.update(|cx| IdeHost::with_packages(Mode::Dark, std::slice::from_ref(&pkg), None, None, cx));
        let host = ide.host.clone();
        let first = cx.update(|cx| open_surface(&host, &pkg, None, None, None, cx));
        cx.run_until_parked();
        assert!(host.read_with(cx, |host, _| host.surface(&first)).is_some());
        let second = cx.update(|cx| open_surface(&host, &pkg, None, None, Some(&first), cx));
        cx.run_until_parked();
        let third = cx.update(|cx| open_surface(&host, &pkg, None, None, Some(&second), cx));
        cx.run_until_parked();
        assert_ne!(first, second);
        assert_ne!(second, third);
        host.read_with(cx, |host, _| {
            assert!(host.surface(&first).is_none());
            assert!(host.surface(&second).is_none());
            assert!(host.surface(&third).is_some(), "the second navigation paints");
        });
        cx.update(|_| drop(ide));
        cx.run_until_parked();
    }
}
