//! #EXP-2249 (`scope-picker.json`, `domain::scope_picker`): THE ScopePicker
//! on the desktop, for every place a team or a team › board is chosen: the
//! composers' pill (controls row) and the New issue page's first line. A pill
//! that always shows its value over THE searchable [`Picker`] in sections
//! (Suggested, then the teams, or one section per team of its boards).
//!
//! This module is the glue: the viewer's world off the synced store, the
//! per-account recents in `settings.json`, the default, and the element.

use std::collections::HashMap;
use std::rc::Rc;

use domain::scope_picker::{
    record_scope_use, resolve_scope_default, scope_multi_names, scope_multi_shortcuts, ScopeMultiShortcut, ScopeMultiShortcutId, scope_options, scope_pill_label, scope_recent_key, scope_text_cues, ScopeBoard, ScopeContext, ScopeCues, ScopeDefault,
    ScopeEntry, ScopeIssue, ScopeMode, ScopeOptionsInput, ScopePillInput, ScopeReason, ScopeRepository, ScopeResolveInput, ScopeTeam, ScopeValue,
    ScopeWorld, SCOPE_PICKER, scope_select_change, scope_select_props, ScopeSelectInput,
};
use gpui::prelude::*;
use gpui::{actions, anchored, deferred, div, point, px, AnyElement, App, FocusHandle, Global, KeyBinding, SharedString, Task, WeakEntity, Window, WindowId};
use gpui_component::{h_flex, v_flex, ActiveTheme as _, Disableable as _, ElementExt as _, Icon};

use crate::picker::{Picker, PickerItem};

/// `testIds.pill`.
pub(crate) const TEST_ID_PILL: &str = "scope-pill";
/// The popup's width: a team's or a board's line with its prefix.
const POPUP_W: f32 = 288.;
/// The popup's height where it has the room (the field + eight rows).
const POPUP_WANTED_H: f32 = 360.;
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
        if self.surface == Surface::Move {
            return scope_pill_label(&ScopePillInput { world: world(self.only.as_deref(), cx), mode: self.mode(), multi: self.multi, value: self.value.clone() });
        }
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
        if self.surface != Surface::Move {
            return self.build_select(window, cx);
        }
        let label = self.label(cx);
        // #EXP-2321: a multi pill's tooltip names its checked teams.
        let names = self.multi.then(|| SharedString::from(self.names(cx).join(", ")));
        let chosen = self.multi || self.value.board_id.is_some() || (self.surface == Surface::Chat && self.value.team_id.is_some());
        let hint = reason_hint(self.resolved.as_ref().and_then(|resolved| resolved.reason));
        let flash = self.flash;
        let state = window.use_keyed_state(SharedString::from(format!("{}-scope-state", self.id)), cx, |_, _| PillState { flashed: flash, flashing: false, open: false, return_focus: None, host: None, enabled: true, _flash: None });
        let (flashing, shortcut_open) = state.update(cx, |state, cx| {
            state.host = self.host.clone();
            state.enabled = !self.disabled && self.surface != Surface::Move;
            state.sync_flash(flash, cx);
            (state.flashing, state.open)
        });
        register(window.window_handle().window_id(), &state, cx);
        let trigger = crate::pickers::chip_button(SharedString::from(format!("{}-{TEST_ID_PILL}", self.id)), cx)
            .accessibility_label(SharedString::from(label.clone()))
            .when(flashing, |trigger| trigger.bg(cx.theme().primary).text_color(cx.theme().primary_foreground))
            .child(crate::pickers::chip_label(SharedString::from(label), !chosen && !flashing, cx).max_w(px(match self.surface {
                Surface::Chat => PILL_LABEL_MAX_W,
                Surface::Issue | Surface::Move => crate::pickers::CHIP_LABEL_MAX_W,
            })))
            .child(Icon::new(crate::icons::registry::UI_CHEVRON_DOWN).size(px(12.)).text_color(cx.theme().muted_foreground))
            .disabled(self.disabled)
            .when_some(names.or(hint.clone()), |trigger, tip| trigger.tooltip(tip));
        // Where the pill painted: the popup opens to the side with the room.
        let slot = window
            .use_keyed_state(SharedString::from(format!("{}-scope-bounds", self.id)), cx, |_, _| {
                Rc::new(std::cell::Cell::new(gpui::Bounds::<gpui::Pixels>::default()))
            })
            .read(cx)
            .clone();
        let fit = crate::picker::issue_picker::popover_fit(slot.get(), window.viewport_size(), POPUP_WANTED_H);
        let view = window.current_view();
        let measured = slot.get().size.height > px(0.);
        let current = self.multi_current(window, cx);
        let mut picker = self.picker_at(trigger.into_any_element(), current, cx).fit(fit);
        if measured && self.surface != Surface::Move && crate::screens::dev_scope_picker(self.surface == Surface::Chat) {
            picker = picker.open(Rc::new(|_, _| {}));
        } else if measured && shortcut_open {
            let state = state.clone();
            picker = picker.open(Rc::new(move |window, cx| {
                let back = state.update(cx, |state, cx| {
                    state.open = false;
                    cx.notify();
                    state.return_focus.take()
                });
                if let Some(back) = back {
                    window.defer(cx, move |window, cx| back.focus(window, cx));
                }
            }));
        }
        let why = hint.filter(|_| flashing && measured && !shortcut_open).map(|hint| {
            let tooltip = gpui_component::tooltip::Tooltip::new(hint).build(window, cx);
            let at = slot.get();
            // The tooltip brings its own margin.
            deferred(anchored().position(point(at.origin.x, at.origin.y + px(8.))).anchor(gpui::Anchor::BottomLeft).child(tooltip))
                .with_priority(gpui_base::POPUP_PRIORITY)
        });
        let picker = picker.render(window, cx);
        div()
            .child(picker)
            .children(why)
            .on_prepaint(move |bounds, _, cx| {
                if slot.get() != bounds {
                    slot.set(bounds);
                    cx.notify(view);
                }
            })
            .into_any_element()
    }

    /// #EXP-2625: the pill + popup ARE one genUI Select in its own surface
    /// (presets, `{count} teams`, avatars, search past 8, the phone sheet);
    /// its `change` maps through `scopeSelectChange` to the host's callbacks.
    fn build_select(self, window: &mut Window, cx: &mut App) -> AnyElement {
        let current = self.multi_current(window, cx);
        let mut props = self.select_props(current, cx);
        if self.disabled {
            props["disabled"] = serde_json::json!(true);
        }
        // The chord (⌘⇧E) OPENS the popup: `open` is bound to `/open`.
        props["open"] = serde_json::json!({"@path": "/open"});
        let tree = serde_json::json!({"id": "scope-root", "component": "Box", "style": {"display": "flex", "flexDirection": "row", "minWidth": 0},
            "children": [{"id": "scope", "component": "Select", "props": props, "on": {"change": {"event": {"name": SCOPE_CHANGE}}}}]});
        let flash = self.flash;
        let state = window.use_keyed_state(SharedString::from(format!("{}-scope-state", self.id)), cx, |_, _| PillState { flashed: flash, flashing: false, open: false, return_focus: None, host: None, enabled: true, _flash: None });
        let shortcut_open = state.update(cx, |state, _| {
            state.host = self.host.clone();
            state.enabled = !self.disabled;
            std::mem::take(&mut state.open)
        });
        register(window.window_handle().window_id(), &state, cx);
        let calls = SelectCalls {
            world: world(self.only.as_deref(), cx),
            mode: self.mode(),
            multi: self.multi,
            locked: self.multi_pick.as_ref().and_then(|m| m.locked.clone()),
            before: self.value.team_ids.clone(),
            on_pick: self.on_pick.clone(),
            on_set: self.multi_pick.as_ref().map(|m| m.on_set.clone()),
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
        let view = slot.update(cx, |slot, cx| {
            *slot.calls.borrow_mut() = Some(calls);
            if slot.shown != tree {
                slot.shown = tree.clone();
                if let Ok(nested) = serde_json::from_value::<eui_core::types::NestedNode>(tree) {
                    slot.view.update(cx, |view, cx| {
                        view.set_nested(nested, cx);
                    });
                }
            }
            if shortcut_open {
                slot.view.update(cx, |view, cx| {
                    let _ = view.set_data("/open", Some(serde_json::json!(true)), cx);
                });
            }
            slot.view.clone()
        });
        div().id(SharedString::from(format!("{}-{TEST_ID_PILL}", self.id))).flex().min_w_0().child(view).into_any_element()
    }

    /// #EXP-2321 `scopeMultiNames`: the checked teams' names, sidebar order.
    pub(crate) fn names(&self, cx: &App) -> Vec<String> {
        scope_multi_names(&world(self.only.as_deref(), cx).teams, self.value.team_ids.as_deref())
    }

    /// The multi arm's `current` team: its own, else the window's.
    fn multi_current(&self, window: &Window, cx: &App) -> Option<String> {
        let multi = self.multi_pick.as_ref().filter(|_| self.multi)?;
        multi.current.clone().or_else(|| {
            let nav = crate::navigation::nav_for_window_id(window.window_handle().window_id(), cx)?;
            crate::navigation::screen_team_id(&nav, cx)
        })
    }

    /// THE popup on a trigger of the host's own ([`crate::issue_move`]).
    pub(crate) fn picker(&self, trigger: AnyElement, cx: &mut App) -> Picker<String> {
        self.picker_at(trigger, None, cx)
    }

    /// [`Self::picker`] with the multi arm's `current` team resolved.
    fn picker_at(&self, trigger: AnyElement, current: Option<String>, cx: &mut App) -> Picker<String> {
        let mode = self.mode();
        let world = world(self.only.as_deref(), cx);
        let recents = if self.multi { Vec::new() } else { recents(self.surface, cx) };
        let input = ScopeOptionsInput { world, mode, multi: self.multi, recents, resolved: self.resolved.clone(), query: String::new() };
        let sections = scope_options(&input);
        let keys: Vec<(String, String)> =
            sections.iter().flat_map(|section| section.options.iter().map(|option| (section.id.clone(), option.id.clone()))).collect();
        let items: Vec<PickerItem<String>> = sections
            .iter()
            .flat_map(|section| section.options.iter().map(|option| (section.title.clone(), option)))
            .map(|(title, option)| {
                let item = PickerItem::new(option.id.clone(), option.label.clone()).section(title);
                match &option.hint {
                    Some(hint) => item.description(hint.clone()),
                    None => item,
                }
            })
            .collect();
        let prefixes: HashMap<String, SharedString> = sections
            .iter()
            .flat_map(|section| &section.options)
            .filter_map(|option| Some((option.id.clone(), SharedString::from(option.prefix.clone()?))))
            .collect();
        let checked: Vec<String> = match (self.multi, &self.value) {
            (true, value) => {
                let all = || input.world.teams.iter().map(|team| team.id.clone()).collect();
                value.team_ids.clone().unwrap_or_else(all)
            }
            (false, value) => value.board_id.iter().chain(value.team_id.iter().filter(|_| mode == ScopeMode::Team)).cloned().collect(),
        };
        let on_pick = self.on_pick.clone();
        let before = checked.clone();
        let multi = self.multi;
        let on_change: crate::picker::OnPickerChange<String> = Rc::new(move |next, window, cx| {
            // A set's one difference is the toggled row.
            let picked = match multi {
                true => next.iter().find(|id| !before.contains(id)).or_else(|| before.iter().find(|id| !next.contains(id))).cloned(),
                false => next.into_iter().next(),
            };
            if let Some(picked) = picked {
                on_pick(picked, window, cx);
            }
        });
        let mut picker = match multi {
            true => Picker::multi(items, checked.clone(), trigger, on_change).toggle_keys(),
            false => Picker::single(items, checked.first().cloned(), trigger, on_change).search(true),
        };
        // #EXP-2321: All teams / Only this team under the search field.
        if let Some(pick) = self.multi_pick.clone().filter(|_| multi) {
            let teams = input.world.teams.clone();
            let team_ids = self.value.team_ids.clone();
            let id = self.id.clone();
            let disabled = self.disabled;
            picker = picker.header(move |_, cx| {
                let chips = scope_multi_shortcuts(&teams, team_ids.as_deref(), current.as_deref());
                Some(shortcut_chips(&id, chips, disabled, &pick.on_set, cx))
            });
        }
        let marks = checked;
        picker
            .id(SharedString::from(format!("{}-scope-picker", self.id)))
            .width(px(POPUP_W))
            .empty_text("No results")
            .shortcuts()
            .disabled(self.disabled)
            .rank(move |items, query, _| {
                if query.is_empty() {
                    return (0..items.len()).collect();
                }
                let hits = scope_options(&ScopeOptionsInput { query: query.to_string(), ..input.clone() });
                let wanted: Vec<(&str, &str)> =
                    hits.iter().flat_map(|section| section.options.iter().map(|option| (section.id.as_str(), option.id.as_str()))).collect();
                (0..items.len()).filter(|ix| keys.get(*ix).is_some_and(|(section, id)| wanted.contains(&(section.as_str(), id.as_str())))).collect()
            })
            .render_item(move |item, cx| row_body(mode, item, prefixes.get(&item.value).cloned(), multi && marks.contains(&item.value), cx))
    }
}

/// #EXP-2321: the multi arm's two shortcut chips (THE select pill), over
/// the rows.
fn shortcut_chips(id: &SharedString, chips: Vec<ScopeMultiShortcut>, disabled: bool, on_set: &OnScopeSet, cx: &App) -> AnyElement {
    let test_ids = &SCOPE_PICKER.multi_pick.test_ids;
    h_flex()
        .w_full()
        .px_2()
        .pb_1()
        .gap_1p5()
        .children(chips.into_iter().map(|chip| {
            let test_id = match chip.id {
                ScopeMultiShortcutId::All => &test_ids.all,
                ScopeMultiShortcutId::Only => &test_ids.only,
            };
            let enabled = chip.enabled && !disabled;
            let on_set = on_set.clone();
            let team_ids = chip.team_ids.clone();
            crate::surface::glass_pill(
                SharedString::from(format!("{id}-{test_id}")),
                crate::surface::PillSize::Sm,
                match enabled {
                    true => crate::surface::PillMode::Select { selected: chip.active },
                    false => crate::surface::PillMode::Readonly,
                },
                cx,
            )
            .aria_label(SharedString::from(chip.label.clone()))
            .child(SharedString::from(chip.label))
            .when(!enabled, |pill| pill.opacity(0.5))
            .when(enabled, |pill| pill.on_click(move |_, window, cx| on_set(team_ids.clone(), window, cx)))
        }))
        .into_any_element()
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

/// A row: THE team avatar or the board's icon in its colour, the name over
/// its muted hint, the prefix (multi: the check) trailing.
fn row_body(mode: ScopeMode, item: &PickerItem<String>, prefix: Option<SharedString>, check: bool, cx: &mut App) -> AnyElement {
    let muted = cx.theme().muted_foreground;
    let store = sync::Store::try_global(cx).map(|store| store.collections().clone());
    let lead = match (mode, store) {
        (ScopeMode::Team, Some(store)) => {
            let url = store.teams.read(cx).get(&item.value).and_then(|team| team.icon_url.clone());
            Some(crate::user_avatar::team_avatar(url.as_deref(), 16., cx))
        }
        (ScopeMode::TeamBoard, Some(store)) => store.boards.read(cx).get(&item.value).cloned().map(|board| {
            let tint = board.color.as_deref().and_then(crate::settings::parse_hex_color).unwrap_or_else(crate::issue_header::board_fallback_color);
            crate::icons::board_icon(&board).size(px(14.)).text_color(tint).into_any_element()
        }),
        _ => None,
    };
    let line = |text: SharedString| div().w_full().truncate().child(text);
    h_flex()
        .flex_1()
        .min_w_0()
        .items_center()
        .gap_2()
        .children(lead.map(|lead| div().flex_shrink_0().child(lead)))
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .child(line(item.label.clone()))
                .children(item.description.clone().map(|hint| line(hint).text_xs().text_color(muted))),
        )
        .children(prefix.map(|prefix| div().flex_shrink_0().text_xs().text_color(muted).child(prefix)))
        .when(check, |row| row.child(crate::picker::search_list::row_check(cx)))
        .into_any_element()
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
    window: gpui::AnyWindowHandle,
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
