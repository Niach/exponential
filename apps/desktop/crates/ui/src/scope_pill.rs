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
    record_scope_use, resolve_scope_default, scope_options, scope_pill_label, scope_recent_key, ScopeBoard, ScopeContext, ScopeCues, ScopeDefault,
    ScopeEntry, ScopeIssue, ScopeMode, ScopeOptionsInput, ScopePillInput, ScopeReason, ScopeRepository, ScopeResolveInput, ScopeTeam, ScopeValue,
    ScopeWorld, SCOPE_PICKER,
};
use gpui::prelude::*;
use gpui::{div, px, AnyElement, App, Global, SharedString, Window};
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

/// The `#IDENT`s a text names (`cues.issueRefs`).
pub(crate) fn issue_refs(text: &str) -> Vec<String> {
    text.split('#')
        .skip(1)
        .filter_map(|rest| {
            let reference: String = rest.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '-').collect();
            let (prefix, number) = reference.rsplit_once('-')?;
            (!prefix.is_empty() && !number.is_empty() && number.chars().all(|c| c.is_ascii_digit())).then(|| reference.clone())
        })
        .collect()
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
    pub(crate) on_pick: OnScopePick,
}

impl ScopePill {
    fn mode(&self) -> ScopeMode {
        match self.surface {
            Surface::Chat => ScopeMode::Team,
            Surface::Issue | Surface::Move => ScopeMode::TeamBoard,
        }
    }

    /// What the pill reads (`scopePillLabel`).
    pub(crate) fn label(&self, cx: &App) -> String {
        scope_pill_label(&ScopePillInput { world: world(self.only.as_deref(), cx), mode: self.mode(), multi: self.multi, value: self.value.clone() })
    }

    /// The pill's width in a controls row, for a host that must give it one.
    pub(crate) fn width(label: &str, window: &Window) -> f32 {
        let font = window.text_style().font();
        let run = gpui::TextRun { len: label.len(), font, color: gpui::black(), background_color: None, underline: None, strikethrough: None };
        let size = px(12.);
        let text = window.text_system().shape_line(SharedString::from(label.to_string()), size, &[run], None);
        // The pill's insets, its border, the gap and the caret.
        f32::from(text.width).min(PILL_LABEL_MAX_W).ceil() + 38.
    }

    pub(crate) fn render(self, _cx: &App) -> AnyElement {
        crate::picker::deferred(move |window, cx| self.build(window, cx)).into_any_element()
    }

    fn build(self, window: &mut Window, cx: &mut App) -> AnyElement {
        let label = self.label(cx);
        let chosen = self.multi || self.value.board_id.is_some() || (self.surface == Surface::Chat && self.value.team_id.is_some());
        let hint = reason_hint(self.resolved.as_ref().and_then(|resolved| resolved.reason));
        let trigger = crate::pickers::chip_button(SharedString::from(format!("{}-{TEST_ID_PILL}", self.id)), cx)
            .accessibility_label(SharedString::from(label.clone()))
            .child(crate::pickers::chip_label(SharedString::from(label), !chosen, cx).max_w(px(match self.surface {
                Surface::Chat => PILL_LABEL_MAX_W,
                Surface::Issue | Surface::Move => crate::pickers::CHIP_LABEL_MAX_W,
            })))
            .child(Icon::new(crate::icons::registry::UI_CHEVRON_DOWN).size(px(12.)).text_color(cx.theme().muted_foreground))
            .disabled(self.disabled)
            .when_some(hint, |trigger, hint| trigger.tooltip(hint));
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
        let mut picker = self.picker(trigger.into_any_element(), cx).fit(fit);
        if measured && self.surface != Surface::Move && crate::screens::dev_scope_picker(self.surface == Surface::Chat) {
            picker = picker.open(Rc::new(|_, _| {}));
        }
        let picker = picker.render(window, cx);
        div()
            .child(picker)
            .on_prepaint(move |bounds, _, cx| {
                if slot.get() != bounds {
                    slot.set(bounds);
                    cx.notify(view);
                }
            })
            .into_any_element()
    }

    /// THE popup on a trigger of the host's own ([`crate::issue_move`]).
    pub(crate) fn picker(&self, trigger: AnyElement, cx: &mut App) -> Picker<String> {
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
        let picker = match multi {
            true => Picker::multi(items, checked.clone(), trigger, on_change),
            false => Picker::single(items, checked.first().cloned(), trigger, on_change).search(true),
        };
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
            let tint = board.color.as_deref().and_then(crate::settings::parse_hex_color).unwrap_or(muted);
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
    fn a_text_names_its_issues() {
        assert_eq!(issue_refs("see #FEED-306, and (#EXP-1) not # or #x"), ["FEED-306", "EXP-1"]);
        assert!(issue_refs("plain FEED-306").is_empty());
    }
}
