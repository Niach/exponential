//! #EXP-2249 (`scope-picker.json`, `domain::scope_picker`): THE ScopePicker
//! on the desktop, for every place a team or a team › board is chosen: the
//! composers' pill (controls row) and the New issue page's first line. A pill
//! that always shows its value: #EXP-2625 / #EXP-2628 THE genUI Select
//! (sections: the teams, or one section per team of its boards), also under
//! a host's own trigger or at the row menu's pointer ([`Hosted`]).
//!
//! This module is the glue: the viewer's world off the synced store, the
//! per-account recents in `settings.json`, the default, and the element.

use std::collections::HashMap;
use std::rc::Rc;

use domain::scope_picker::{
    record_scope_use, resolve_scope_default, scope_recent_key, scope_text_cues, ScopeBoard, ScopeContext, ScopeCues, ScopeDefault,
    ScopeEntry, ScopeIssue, ScopeMode, ScopeReason, ScopeRepository, ScopeResolveInput, ScopeTeam, ScopeValue,
    ScopeWorld, SCOPE_PICKER, scope_select_change, scope_select_props, ScopeSelectInput,
};
use gpui::prelude::*;
use gpui::{actions, div, px, AnyElement, App, FocusHandle, Global, KeyBinding, SharedString, Task, WeakEntity, Window, WindowId};

/// `testIds.pill`.
pub(crate) const TEST_ID_PILL: &str = "scope-pill";
/// The pill in a composer's controls row ellipsizes past this.
pub(crate) const PILL_LABEL_MAX_W: f32 = 180.;

/// A surface of the fixture's `storage.surfaces` the desktop has.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Surface {
    Chat,
    Issue,
    /// Moving an issue (#EXP-2268): team › board, no recents, never recorded.
    Move,
}

impl Surface {
    fn id(self) -> &'static str {
        match self {
            Self::Chat => "chat",
            Self::Issue => "issue",
            Self::Move => "move",
        }
    }
}

// ---------------------------------------------------------------------------
// The world
// ---------------------------------------------------------------------------

/// The viewer's teams (sidebar order) and their boards; `only` = one team's.
/// What the pill and the popup read.
pub(crate) fn world(only: Option<&str>, cx: &App) -> ScopeWorld {
    let Some(store) = sync::Store::try_global(cx) else {
        return ScopeWorld { teams: Vec::new(), boards: Vec::new(), repositories: Vec::new(), issues: Vec::new() };
    };
    let collections = store.collections();
    let teams: Vec<ScopeTeam> = collections
        .teams_sorted(cx)
        .into_iter()
        .filter(|team| only.is_none_or(|only| only == team.id))
        .map(|team| ScopeTeam { id: team.id, name: team.name, last_activity_at: None })
        .collect();
    let boards = teams
        .iter()
        .flat_map(|team| collections.boards_in_team(&team.id, cx).into_iter().enumerate())
        .map(|(at, board)| ScopeBoard {
            id: board.id,
            team_id: board.team_id,
            name: board.name,
            prefix: board.prefix.unwrap_or_default(),
            // The canonical order is already applied (ties, nulls).
            sort_order: at as f64,
            icon: board.icon,
            repository_id: board.repository_id,
            color: board.color,
        })
        .collect();
    ScopeWorld { teams, boards, repositories: Vec::new(), issues: Vec::new() }
}

/// [`world`] with what only the resolver reads: the viewer's activity per
/// team, the repositories, the synced issues `refs` name.
fn resolve_world(only: Option<&str>, refs: &[String], cx: &App) -> ScopeWorld {
    let mut world = world(only, cx);
    let Some(store) = sync::Store::try_global(cx) else { return world };
    let collections = store.collections();
    world.repositories = collections
        .repositories
        .read(cx)
        .iter()
        .map(|repo| ScopeRepository { id: repo.id.clone(), team_id: repo.team_id.clone(), full_name: repo.full_name.clone() })
        .collect();
    let refs: Vec<String> = refs.iter().map(|reference| reference.trim().to_uppercase()).collect();
    let me = crate::queries::active_account(cx).map(|account| account.user_id);
    let team_of: HashMap<&str, &str> = world.boards.iter().map(|board| (board.id.as_str(), board.team_id.as_str())).collect();
    let mut latest: HashMap<String, String> = HashMap::new();
    let mut touch = |team: &str, at: Option<&str>| {
        // Postgres' text form and ISO-8601 compare alike once the date and
        // the time are joined the same way.
        let Some(at) = at.map(|at| at.replacen(' ', "T", 1)) else { return };
        let entry = latest.entry(team.to_string()).or_default();
        if at > *entry {
            *entry = at;
        }
    };
    for issue in collections.issues.read(cx).iter() {
        if refs.iter().any(|reference| *reference == issue.identifier.to_uppercase()) {
            world.issues.push(ScopeIssue { identifier: issue.identifier.clone(), board_id: issue.board_id.clone() });
        }
        if me.is_some() && issue.creator_id == me {
            if let Some(team) = team_of.get(issue.board_id.as_str()) {
                touch(team, issue.created_at.as_deref());
            }
        }
    }
    for session in collections.sessions.read(cx).iter() {
        if me.is_some() && session.user_id == me && session.parent_id.is_none() {
            if let Some(team) = session.team_id.as_deref() {
                touch(team, session.updated_at.as_deref().or(session.created_at.as_deref()));
            }
        }
    }
    drop(team_of);
    for team in &mut world.teams {
        team.last_activity_at = latest.remove(&team.id);
    }
    world
}

/// What a surface knows when it opens.
#[derive(Clone, Debug, Default)]
pub(crate) struct Open {
    pub(crate) context: ScopeContext,
    pub(crate) cues: ScopeCues,
}

impl Open {
    pub(crate) fn team(team_id: Option<String>) -> Self {
        Self { context: ScopeContext { team_id, ..Default::default() }, ..Default::default() }
    }
}

/// THE default of `surface` (`resolveScopeDefault`).
pub(crate) fn resolve(surface: Surface, open: &Open, cx: &mut App) -> ScopeDefault {
    let recents = recents(surface, cx);
    resolve_scope_default(&ScopeResolveInput {
        world: resolve_world(None, &open.cues.issue_refs, cx),
        mode: match surface {
            Surface::Chat => ScopeMode::Team,
            Surface::Issue | Surface::Move => ScopeMode::TeamBoard,
        },
        surface: Some(surface.id().into()),
        multi: false,
        context: open.context.clone(),
        cues: open.cues.clone(),
        recents,
    })
}

/// #EXP-2273: the cues of what is written (`scopeTextCues`).
pub(crate) fn text_cues(text: &str) -> ScopeCues {
    let cues = scope_text_cues(text);
    ScopeCues { issue_refs: cues.issue_refs, url: cues.url, repository_id: None }
}

/// #EXP-2273: the repository cue of a new chat (`scopeRepositoryCue`).
pub(crate) fn repository_cue(picked: Option<&str>, device_row: Option<&str>, cx: &App) -> Option<String> {
    let collections = sync::Store::try_global(cx)?.collections().clone();
    let names: Vec<String> = match device_row.filter(|row| !row.is_empty()) {
        Some(row) => collections
            .device_worktrees
            .read(cx)
            .iter()
            .filter(|tree| tree.device_row_id.as_deref() == Some(row))
            .filter_map(|tree| tree.repo_full_name.clone())
            .collect(),
        None => Vec::new(),
    };
    let repositories: Vec<ScopeRepository> = match names.is_empty() {
        true => Vec::new(),
        false => collections
            .repositories
            .read(cx)
            .iter()
            .map(|repo| ScopeRepository { id: repo.id.clone(), team_id: repo.team_id.clone(), full_name: repo.full_name.clone() })
            .collect(),
    };
    domain::scope_picker::scope_repository_cue(picked, &names, &repositories)
}

/// The hint a pill carries for `reason` (`reasonHints`).
pub(crate) fn reason_hint(reason: Option<ScopeReason>) -> Option<SharedString> {
    let key = serde_json::to_value(reason?).ok()?;
    SCOPE_PICKER.reason_hints.get(key.as_str()?)?.clone().map(SharedString::from)
}

// ---------------------------------------------------------------------------
// The recents
// ---------------------------------------------------------------------------

/// The recents in memory, by storage key (read off `settings.json` once).
#[derive(Default)]
struct Recents(HashMap<String, Vec<ScopeEntry>>);

impl Global for Recents {}

fn storage_key(surface: Surface, cx: &App) -> Option<String> {
    if surface == Surface::Move {
        return None;
    }
    sync::Store::try_global(cx)?;
    crate::queries::active_account(cx).map(|account| scope_recent_key(&account.id, surface.id()))
}

/// The account's last picks on `surface`, newest first. The old `lastBoardId`
/// seeds the issue recents once (`storage.legacy`).
pub(crate) fn recents(surface: Surface, cx: &mut App) -> Vec<ScopeEntry> {
    let Some(key) = storage_key(surface, cx) else { return Vec::new() };
    if let Some(entries) = cx.try_global::<Recents>().and_then(|recents| recents.0.get(&key)) {
        return entries.clone();
    }
    let stored = crate::navigation::load_setting(cx, &key).and_then(|value| serde_json::from_value::<Vec<ScopeEntry>>(value).ok());
    let entries = match stored {
        Some(entries) => entries,
        None if surface == Surface::Issue => {
            let Some(board_id) = crate::navigation::last_board_setting(cx) else { return Vec::new() };
            let board = sync::Store::try_global(cx).and_then(|store| store.collections().boards.read(cx).get(&board_id).cloned());
            // Not synced yet: asked again.
            let Some(board) = board else { return Vec::new() };
            let seed = vec![ScopeEntry { team_id: board.team_id, board_id: Some(board_id) }];
            crate::navigation::persist_setting(cx, key.clone(), serde_json::json!(seed));
            seed
        }
        None => Vec::new(),
    };
    cx.default_global::<Recents>().0.insert(key, entries.clone());
    entries
}

/// A successful create's destination (`recordScopeUse`).
pub(crate) fn record(surface: Surface, team_id: &str, board_id: Option<&str>, cx: &mut App) {
    let Some(key) = storage_key(surface, cx) else { return };
    let before = recents(surface, cx);
    let entry = ScopeEntry { team_id: team_id.into(), board_id: board_id.map(str::to_string) };
    let next = record_scope_use(&before, &entry);
    if next == before {
        return;
    }
    cx.default_global::<Recents>().0.insert(key.clone(), next.clone());
    crate::navigation::persist_setting(cx, key, serde_json::json!(next));
}

// ---------------------------------------------------------------------------
// The shortcut (#EXP-2273, the fixture's `shortcut`)
// ---------------------------------------------------------------------------

actions!(
    exp,
    [
        /// Open the focused surface's ScopePicker.
        OpenScopePicker,
    ]
);

/// The pills on screen, as they last painted.
#[derive(Default)]
struct Pills(Vec<(WindowId, WeakEntity<PillState>)>);

impl Global for Pills {}

/// What a pill keeps across frames.
struct PillState {
    /// The last cue it flashed for.
    flashed: u32,
    flashing: bool,
    /// The shortcut opened the popup.
    open: bool,
    /// Where the focus goes back to once it closes.
    return_focus: Option<FocusHandle>,
    /// The surface the pill belongs to.
    host: Option<FocusHandle>,
    enabled: bool,
    _flash: Option<Task<()>>,
}

impl PillState {
    /// `flash` counted on: the pill flashes for the fixture's time.
    fn sync_flash(&mut self, flash: u32, cx: &mut gpui::Context<Self>) {
        if self.flashed == flash {
            return;
        }
        self.flashed = flash;
        self.flashing = true;
        self._flash = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(std::time::Duration::from_millis(SCOPE_PICKER.flash.duration_ms)).await;
            let _ = this.update(cx, |this, cx| {
                this.flashing = false;
                cx.notify();
            });
        }));
    }
}

/// Bind the chord. Called once from [`crate::init`].
pub(crate) fn init(cx: &mut App) {
    // `load`, not `new`: the `secondary-` alias is the host's.
    match KeyBinding::load(&SCOPE_PICKER.shortcut.desktop, Box::new(OpenScopePicker), None, false, None, cx) {
        Ok(binding) => cx.bind_keys([binding]),
        Err(error) => log::error!("scope picker chord: {error}"),
    }
    // Global: the surface with the focus may be anywhere around the pill.
    cx.on_action(|_: &OpenScopePicker, cx| {
        cx.defer(|cx| {
            let Some(window) = cx.active_window() else { return };
            let _ = window.update(cx, |_, window, cx| open_focused(window, cx));
        });
    });
}

/// Open the pill whose surface holds the focus, else the last one painted.
fn open_focused(window: &mut Window, cx: &mut App) {
    let window_id = window.window_handle().window_id();
    let pills: Vec<gpui::Entity<PillState>> = cx
        .try_global::<Pills>()
        .map(|pills| pills.0.iter().filter(|(id, _)| *id == window_id).filter_map(|(_, pill)| pill.upgrade()).collect())
        .unwrap_or_default();
    let pills: Vec<_> = pills.into_iter().filter(|pill| pill.read(cx).enabled).collect();
    let focused = pills.iter().rev().find(|pill| pill.read(cx).host.as_ref().is_some_and(|host| host.contains_focused(window, cx)));
    let Some(pill) = focused.or(pills.last()).cloned() else { return };
    let back = window.focused(cx);
    pill.update(cx, |pill, cx| {
        if !pill.open {
            pill.open = true;
            pill.return_focus = back;
            cx.notify();
        }
    });
}

// ---------------------------------------------------------------------------
// The element
// ---------------------------------------------------------------------------

/// What a pick lands on: the picked option's id (a board in teamBoard mode,
/// a team in team mode; multi = the toggled team).
pub(crate) type OnScopePick = Rc<dyn Fn(String, &mut Window, &mut App)>;

/// One pill.
#[derive(Clone)]
pub(crate) struct ScopePill {
    /// Namespaces the element ids (several composers on screen at once).
    pub(crate) id: SharedString,
    pub(crate) surface: Surface,
    pub(crate) multi: bool,
    /// multi: the checked teams (`team_ids`, `None` = every team).
    pub(crate) value: ScopeValue,
    /// The default as it was resolved (leads Suggested, carries the reason);
    /// `None` once the viewer picked.
    pub(crate) resolved: Option<ScopeDefault>,
    /// The boards (and teams) of one team alone (a chat's new issue).
    pub(crate) only: Option<String>,
    pub(crate) disabled: bool,
    /// #EXP-2273: counts the cues that moved the pick (each flashes the pill).
    pub(crate) flash: u32,
    /// The surface the pill belongs to (the shortcut asks who has the focus).
    pub(crate) host: Option<FocusHandle>,
    /// #EXP-2321 (`multiPick`): the multi arm's shortcuts and its lock.
    pub(crate) multi_pick: Option<MultiPick>,
    pub(crate) on_pick: OnScopePick,
}

/// A whole new checked set (`None` = every team), a shortcut chip's press.
pub(crate) type OnScopeSet = Rc<dyn Fn(Option<Vec<String>>, &mut Window, &mut App)>;

/// #EXP-2321: what the multi arm knows beyond its rows.
#[derive(Clone)]
pub(crate) struct MultiPick {
    /// `Only this team`'s team (a plain chat's own); `None` = the window's
    /// team ([`crate::navigation::screen_team_id`]), the Assistant's.
    pub(crate) current: Option<String>,
    /// The team that never unchecks (a plain chat's own).
    pub(crate) locked: Option<String>,
    pub(crate) on_set: OnScopeSet,
}

impl ScopePill {
    fn mode(&self) -> ScopeMode {
        match self.surface {
            Surface::Chat => ScopeMode::Team,
            Surface::Issue | Surface::Move => ScopeMode::TeamBoard,
        }
    }

    /// What the pill reads: #EXP-2625 the genUI Select's trigger (a picked
    /// option's name, a checked preset, `{count} teams`, else the placeholder).
    pub(crate) fn label(&self, cx: &App) -> String {
        let props = self.select_props(None, cx);
        select_trigger_text(&props)
    }

    /// #EXP-2625 (scope-picker.json `select`): the genUI Select's props.
    fn select_props(&self, current: Option<String>, cx: &App) -> serde_json::Value {
        let world = world(self.only.as_deref(), cx);
        let images: HashMap<String, Option<String>> = sync::Store::try_global(cx)
            .map(|store| {
                let teams = store.collections().teams.read(cx);
                world.teams.iter().map(|t| (t.id.clone(), teams.get(&t.id).and_then(|row| row.icon_url.clone()))).collect()
            })
            .unwrap_or_default();
        let current = current.or_else(|| self.multi_pick.as_ref().and_then(|m| m.current.clone()));
        let reason = self.resolved.as_ref().and_then(|resolved| resolved.reason);
        scope_select_props(&ScopeSelectInput { world, mode: self.mode(), multi: self.multi, value: self.value.clone(), current, images, reason })
    }

    /// The pill's width in a controls row, for a host that must give it one:
    /// #EXP-2625 the genUI Select's `button` trigger (14 px text, 12 px
    /// insets, the hairline, a 4 gap and the 16 px chevron).
    pub(crate) fn width(label: &str, window: &Window) -> f32 {
        let font = window.text_style().font();
        let run = gpui::TextRun { len: label.len(), font, color: gpui::black(), background_color: None, underline: None, strikethrough: None };
        let size = px(14.);
        let text = window.text_system().shape_line(SharedString::from(label.to_string()), size, &[run], None);
        f32::from(text.width).min(PILL_LABEL_MAX_W).ceil() + 46.
    }

    pub(crate) fn render(self, _cx: &App) -> AnyElement {
        crate::picker::deferred(move |window, cx| self.build(window, cx)).into_any_element()
    }

    fn build(self, window: &mut Window, cx: &mut App) -> AnyElement {
        self.build_select(None, window, cx)
    }

    /// #EXP-2628: THE Select under a host's own trigger (the issue header's
    /// board chip) or with none at all (the row menu's "Move to board", at
    /// the pointer): its own trigger lies invisible under the host's, so the
    /// popup anchors there, exactly like the web's and the natives'.
    pub(crate) fn hosted(self, host: Hosted) -> AnyElement {
        crate::picker::deferred(move |window, cx| self.build_select(Some(host), window, cx)).into_any_element()
    }

    /// #EXP-2625: the pill + popup ARE one genUI Select in its own surface
    /// (presets, `{count} teams`, avatars, search past 8, the phone sheet);
    /// its `change` maps through `scopeSelectChange` to the host's callbacks.
    fn build_select(self, hosted: Option<Hosted>, window: &mut Window, cx: &mut App) -> AnyElement {
        let current = self.multi_current(window, cx);
        let mut props = self.select_props(current, cx);
        if self.disabled {
            props["disabled"] = serde_json::json!(true);
        }
        // The chord (⌘⇧E) OPENS the popup: `open` is bound to `/open`.
        props["open"] = serde_json::json!({"@path": "/open"});
        let flash = self.flash;
        let state = window.use_keyed_state(SharedString::from(format!("{}-scope-state", self.id)), cx, |_, _| PillState { flashed: flash, flashing: false, open: false, return_focus: None, host: None, enabled: true, _flash: None });
        let (shortcut_open, flashing) = state.update(cx, |state, cx| {
            state.host = self.host.clone();
            // A hosted Select is the host's: the chord never opens it.
            state.enabled = !self.disabled && hosted.is_none();
            // #EXP-2273: a cue moved the pick: the pill wears the accent.
            state.sync_flash(flash, cx);
            (std::mem::take(&mut state.open), state.flashing)
        });
        let tree = match hosted.is_some() {
            false => {
                let mut select = serde_json::json!({"id": "scope", "component": "Select", "props": props, "on": {"change": {"event": {"name": SCOPE_CHANGE}}}});
                if flashing {
                    select["style"] = serde_json::json!({"backgroundColor": "$color.primary", "color": "$color.primaryForeground"});
                }
                serde_json::json!({"id": "scope-root", "component": "Box", "style": {"display": "flex", "flexDirection": "row", "minWidth": 0}, "children": [select]})
            }
            // Hosted: the trigger only anchors the popup (the host's covers it).
            true => serde_json::json!({"id": "scope-root", "component": "Box", "style": {"display": "flex", "width": "100%", "height": "100%"},
                "children": [{"id": "scope", "component": "Select", "props": props, "style": {"opacity": 0, "width": "100%", "height": "100%", "overflow": "hidden"}, "on": {"change": {"event": {"name": SCOPE_CHANGE}}}}]}),
        };
        register(window.window_handle().window_id(), &state, cx);
        let calls = SelectCalls {
            world: world(self.only.as_deref(), cx),
            mode: self.mode(),
            multi: self.multi,
            locked: self.multi_pick.as_ref().and_then(|m| m.locked.clone()),
            before: self.value.team_ids.clone(),
            on_pick: self.on_pick.clone(),
            on_set: self.multi_pick.as_ref().map(|m| m.on_set.clone()),
            on_close: match &hosted {
                Some(Hosted::Hidden { on_close, .. }) => Some(on_close.clone()),
                _ => None,
            },
            window: window.window_handle(),
        };
        let slot = window.use_keyed_state(SharedString::from(format!("{}-scope-select", self.id)), cx, |window, cx| {
            let calls: Rc<std::cell::RefCell<Option<SelectCalls>>> = Rc::new(std::cell::RefCell::new(None));
            let plugin = Rc::new(ScopeSelectPlugin { inner: Rc::new(crate::exponential_ui_host::IdePlugin { media_origin: String::new(), uploads: None }), calls: calls.clone() });
            let view = cx.new(|cx| {
                let options = eui_gpui::view::SurfaceViewOptions {
                    surface_id: "scope-select".into(),
                    theme: eui_core::themes::builtin_theme(crate::exponential_ui_host::THEME_ID),
                    mode: eui_core::theme::Mode::Dark,
                    host: plugin,
                    lift_layers: true,
                    layer_priority: gpui_base::POPUP_PRIORITY,
                    ..Default::default()
                };
                eui_gpui::view::SurfaceView::new(options, window, cx)
            });
            SelectSlot { view, calls, shown: serde_json::Value::Null }
        });
        let hosted_now = hosted.is_some();
        let view = slot.update(cx, |slot, cx| {
            *slot.calls.borrow_mut() = Some(calls);
            // DEV-ONLY captures: the popup starts open (`dev_scope_picker`).
            let first = slot.shown.is_null();
            let dev = first && !hosted_now && self.surface != Surface::Move && crate::screens::dev_scope_picker(self.surface == Surface::Chat);
            if slot.shown != tree {
                slot.shown = tree.clone();
                if let Ok(nested) = serde_json::from_value::<eui_core::types::NestedNode>(tree) {
                    slot.view.update(cx, |view, cx| {
                        view.set_nested(nested, cx);
                    });
                }
            }
            if shortcut_open || dev {
                slot.view.update(cx, |view, cx| {
                    let _ = view.set_data("/open", Some(serde_json::json!(true)), cx);
                });
            }
            slot.view.clone()
        });
        let id = SharedString::from(format!("{}-{TEST_ID_PILL}", self.id));
        match hosted {
            None => div().id(id).flex().min_w_0().child(view).into_any_element(),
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
                            .on_click(move |_, _, cx| {
                                opener.update(cx, |view, cx| {
                                    let _ = view.set_data("/open", Some(serde_json::json!(true)), cx);
                                });
                            })
                            .child(trigger),
                    )
                    .into_any_element()
            }
            // Opened once, as it mounts.
            Some(Hosted::Hidden { .. }) => {
                let opened = window.use_keyed_state(SharedString::from(format!("{}-scope-opened", self.id)), cx, |_, _| false);
                if !*opened.read(cx) {
                    opened.update(cx, |opened, _| *opened = true);
                    let opener = view.clone();
                    window.defer(cx, move |_, cx| {
                        opener.update(cx, |view, cx| {
                            let _ = view.set_data("/open", Some(serde_json::json!(true)), cx);
                        });
                    });
                }
                div().id(id).w(px(1.)).h(px(1.)).child(view).into_any_element()
            }
        }
    }

    /// The multi arm's `current` team: its own, else the window's.
    fn multi_current(&self, window: &Window, cx: &App) -> Option<String> {
        let multi = self.multi_pick.as_ref().filter(|_| self.multi)?;
        multi.current.clone().or_else(|| {
            let nav = crate::navigation::nav_for_window_id(window.window_handle().window_id(), cx)?;
            crate::navigation::screen_team_id(&nav, cx)
        })
    }
}

/// The pill painted: the shortcut finds it, the last painted last.
fn register(window: WindowId, pill: &gpui::Entity<PillState>, cx: &mut App) {
    let pills = &mut cx.default_global::<Pills>().0;
    let last = pills.last().is_some_and(|(id, other)| *id == window && other.entity_id() == pill.entity_id());
    if !last {
        pills.retain(|(_, other)| other.entity_id() != pill.entity_id() && other.upgrade().is_some());
        pills.push((window, pill.downgrade()));
    }
}

/// #EXP-2625: the Select's change event name.
const SCOPE_CHANGE: &str = "scope-change";

/// The pill's genUI surface, kept across frames.
struct SelectSlot {
    view: gpui::Entity<eui_gpui::view::SurfaceView>,
    calls: Rc<std::cell::RefCell<Option<SelectCalls>>>,
    shown: serde_json::Value,
}

/// What a `change` lands on (the latest frame's).
struct SelectCalls {
    world: ScopeWorld,
    mode: ScopeMode,
    multi: bool,
    locked: Option<String>,
    before: Option<Vec<String>>,
    on_pick: OnScopePick,
    on_set: Option<OnScopeSet>,
    /// [`Hosted::Hidden`]: the popup closed.
    on_close: Option<OnScopeClose>,
    window: gpui::AnyWindowHandle,
}

/// The hosted popup closed (picked or dismissed).
pub(crate) type OnScopeClose = Rc<dyn Fn(&mut Window, &mut App)>;

/// #EXP-2628: a Select whose trigger is the host's.
pub(crate) enum Hosted {
    /// The host's own trigger (a chip): a press opens the popup under it.
    Trigger(AnyElement),
    /// No trigger: the popup opens as it mounts, where the host placed it
    /// (the row menu's pointer); `on_close` fires as it closes.
    Hidden { on_close: OnScopeClose },
}

struct ScopeSelectPlugin {
    inner: Rc<dyn eui_gpui::host::HostPlugin>,
    calls: Rc<std::cell::RefCell<Option<SelectCalls>>>,
}

impl eui_gpui::host::HostPlugin for ScopeSelectPlugin {
    fn icon(&self, name: &str) -> Option<SharedString> {
        self.inner.icon(name)
    }

    fn on_unknown(&self, node: &eui_core::surface::PlacedNode) {
        self.inner.on_unknown(node)
    }

    fn on_action(&self, event: &eui_gpui::host::ActionEvent, cx: &mut App) {
        if event.name != SCOPE_CHANGE {
            return;
        }
        // The popup's open / close fires `change {open}` with no value.
        if event.payload.as_ref().and_then(|p| p.get("open")).and_then(serde_json::Value::as_bool) == Some(false) {
            let closed = self.calls.borrow().as_ref().and_then(|c| c.on_close.clone().map(|f| (f, c.window)));
            if let Some((on_close, window)) = closed {
                cx.defer(move |cx| {
                    let _ = window.update(cx, |_, window, cx| on_close(window, cx));
                });
            }
        }
        let Some(payload) = event.payload.as_ref().filter(|p| p.get("value").is_some()) else { return };
        let raw = match &payload["value"] {
            serde_json::Value::Array(values) => values.iter().filter_map(serde_json::Value::as_str).collect::<Vec<_>>().join(","),
            value => value.as_str().unwrap_or_default().to_string(),
        };
        let Some(calls) = self.calls.borrow().as_ref().map(|c| (c.world.clone(), c.mode, c.multi, c.locked.clone(), c.before.clone(), c.on_pick.clone(), c.on_set.clone(), c.window)) else { return };
        let (world, mode, multi, locked, before, on_pick, on_set, window) = calls;
        let next = scope_select_change(&world, mode, multi, &raw, locked.as_deref());
        cx.defer(move |cx| {
            let _ = window.update(cx, |_, window, cx| {
                if !multi {
                    let picked = match mode {
                        ScopeMode::TeamBoard => next.board_id,
                        ScopeMode::Team => next.team_id,
                    };
                    if let Some(id) = picked {
                        on_pick(id, window, cx);
                    }
                    return;
                }
                match on_set {
                    Some(on_set) => on_set(next.team_ids, window, cx),
                    None => {
                        // No set callback: the one toggled team, as a row press.
                        let all: Vec<String> = world.teams.iter().map(|t| t.id.clone()).collect();
                        let was = before.unwrap_or_else(|| all.clone());
                        let now = next.team_ids.unwrap_or(all);
                        if let Some(id) = now.iter().find(|id| !was.contains(id)).or_else(|| was.iter().find(|id| !now.contains(id))) {
                            on_pick(id.clone(), window, cx);
                        }
                    }
                }
            });
        });
    }
}

/// The Select's trigger text for `props` (eui-core's rule).
fn select_trigger_text(props: &serde_json::Value) -> String {
    use eui_core::select_picker::{trigger_text, PickerOption, SelectPreset};
    let options: Vec<PickerOption> = props["options"]
        .as_array()
        .map(|a| a.iter().map(|o| PickerOption { value: o["value"].as_str().unwrap_or_default().into(), label: o["label"].as_str().map(str::to_string), selected_label: o["selectedLabel"].as_str().map(str::to_string), disabled: false, image: None }).collect())
        .unwrap_or_default();
    let value = props["value"].as_str().unwrap_or_default();
    let placeholder = props["placeholder"].as_str().unwrap_or_default().to_string();
    if props["multiple"].as_bool() != Some(true) {
        return options.iter().find(|o| o.value == value).and_then(|o| o.label.clone()).unwrap_or(placeholder);
    }
    let presets: Vec<SelectPreset> = props["presets"]
        .as_array()
        .map(|a| a.iter().map(|p| SelectPreset { label: p["label"].as_str().unwrap_or_default().into(), values: p["values"].as_array().map(|v| v.iter().filter_map(serde_json::Value::as_str).map(str::to_string).collect()), disabled: p["disabled"].as_bool().unwrap_or(false) }).collect())
        .unwrap_or_default();
    let chosen: Vec<String> = value.split(',').filter(|v| !v.is_empty()).map(str::to_string).collect();
    trigger_text(&presets, &options, &chosen, props["countLabel"].as_str()).unwrap_or(placeholder)
}

// ---------------------------------------------------------------------------
// New issue
// ---------------------------------------------------------------------------

/// The preview of a board's next identifier (`FEED-307`).
pub(crate) fn next_identifier(board: &domain::rows::Board, cx: &App) -> String {
    let last = sync::Store::try_global(cx)
        .map(|store| store.collections().issues.read(cx).iter().filter(|issue| issue.board_id == board.id).map(|issue| issue.number).max().unwrap_or(0))
        .unwrap_or(0);
    format!("{}-{}", board.prefix.as_deref().unwrap_or_default(), last + 1)
}

/// share-targets.json `issuePage.copy.submit`.
pub(crate) fn submit_label(prefix: &str) -> String {
    format!("Create {prefix} issue")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_submit_names_the_board_like_the_fixture() {
        let fixture: serde_json::Value =
            serde_json::from_str(include_str!("../../../../../packages/domain-contract/fixtures/share-targets.json")).unwrap();
        let submit = fixture["issuePage"]["copy"]["submit"].as_str().unwrap();
        assert_eq!(submit.replace("{prefix}", "FEED"), submit_label("FEED"));
    }

    #[test]
    fn the_hints_are_the_fixtures() {
        assert_eq!(reason_hint(Some(ScopeReason::Recent)).as_deref(), Some("Last used"));
        assert_eq!(reason_hint(Some(ScopeReason::CueRepo)).as_deref(), Some("This chat's repo"));
        assert_eq!(reason_hint(Some(ScopeReason::Context)), None);
        assert_eq!(reason_hint(None), None);
    }

    #[test]
    fn a_text_is_its_cues() {
        let cues = text_cues("see #FEED-306 at https://github.com/niach/site.");
        assert_eq!(cues.issue_refs, ["FEED-306"]);
        assert_eq!(cues.url.as_deref(), Some("https://github.com/niach/site"));
    }

    /// The chord parses and is nobody else's (the terminal's new tab is
    /// Ctrl+Shift+T).
    #[test]
    fn the_shortcut_parses() {
        for (os, mac) in [(gpui::OperatingSystem::Mac, true), (gpui::OperatingSystem::Linux, false)] {
            let key = gpui::Keystroke::parse_with_os(&SCOPE_PICKER.shortcut.desktop, os).unwrap();
            assert_eq!(key.key, "e");
            assert!(key.modifiers.shift && key.modifiers.platform == mac && key.modifiers.control != mac);
        }
    }
}
