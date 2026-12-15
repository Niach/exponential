//! #FEED-191 NEEDS YOU (`fixtures/needs-you.json`, its `$comment` is the spec;
//! web `packages/ui/src/needs-you.tsx` + `hooks/use-needs-you.ts`, iOS ExpCore
//! NeedsYou.swift, Android domain/NeedsYou.kt): every plan and question waiting
//! on the viewer (#EXP-2776: never a PR). The model is
//! `domain::needs_you::needs_you`, read ONCE over every member team's and the
//! Assistant home's conversation DIGESTS (never a transcript: EXP-1380) and
//! sessions; the rail shows the entry while a row exists, [`NeedsYouView`] the
//! one reading column in the content card. #EXP-2779: every entry IS THE
//! decision card, answered right there; its corner button opens the plan page
//! or the chat that asked.

use std::collections::HashMap;
use std::rc::Rc;

use gpui::prelude::FluentBuilder as _;
use gpui::{
    px, AnyElement, App, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
    Render, ScrollHandle, SharedString, Styled as _, Subscription, Window,
};
use gpui_component::{v_flex, Icon};
use sync::Store;

use domain::needs_you::{
    needs_you, NeedsYouInput, NeedsYouKind, NeedsYouMessageInput, NeedsYouOpens, NeedsYouRow, NeedsYouSessionInput,
    NEEDS_YOU,
};
use domain::decision_card::DecisionKind;
use domain::session_tree::SessionChatRow;

use crate::decision_card::ListEntry;
use crate::icons::registry;
use crate::markdown::ImageCache;
use crate::navigation::{nav_for_window, Navigation};
use crate::user_avatar::RowTeam;

/// The page's reading column (the Chats page's, web `max-w-3xl`).
const COLUMN_W: f32 = 768.;

fn is_waiting_kind(card: Option<&serde_json::Value>) -> bool {
    matches!(card.and_then(|card| card.get("kind")).and_then(|kind| kind.as_str()), Some("plan" | "question" | "ask"))
}

/// One session's share of the fold's input: its row, and the waiting cards
/// of its digest. `None` = not in the list.
type SessionShare = Option<(NeedsYouSessionInput, Vec<NeedsYouMessageInput>)>;

fn session_share(session: &domain::rows::SessionRow, team_ids: &[String], me: Option<&str>, cx: &App) -> SessionShare {
    if !crate::session_data::in_teams_or_personal(session, team_ids, me) {
        return None;
    }
    let agents = Store::global(cx).collections().agents.read(cx);
    let input = NeedsYouSessionInput {
        id: session.id.clone(),
        root_id: session.root_id_or_self().to_string(),
        // An agent conversation = the agent's name, else THE session title.
        // #PERF-9: only a ROOT's name is ever shown (a row's `chat`): a
        // boot titled every session of the team (1.6k) on the main thread.
        name: if session.root_id_or_self() != session.id {
            String::new()
        } else {
            session
                .agent_id
                .as_deref()
                .and_then(|agent_id| agents.get(agent_id))
                .and_then(|agent| agent.name.clone())
                .or_else(|| tracing::trace_span!("needs_you.title").in_scope(|| crate::session_data::session_title_of(&session.id, cx)))
                .unwrap_or_default()
        },
        status: session.status.clone().unwrap_or_default(),
        agent_id: session.agent_id.clone(),
        user_id: session.user_id.clone(),
    };
    let _span = tracing::trace_span!("needs_you.waiting").entered();
    let waiting = crate::session_data::digest_messages_of(&[session], cx)
        .iter()
        .flat_map(|rows| rows.iter())
        .filter(|message| is_waiting_kind(message.card.as_ref()))
        .map(|message| NeedsYouMessageInput {
            id: message.id.clone(),
            session_id: message.session_id.clone(),
            author_session_id: message.author_session_id.clone(),
            body: message.body.clone().unwrap_or_default(),
            created_at: message.created_at.clone().unwrap_or_default(),
            answered_at: message.answered_at.clone(),
            card: message.card.clone(),
        })
        .collect();
    Some((input, waiting))
}

/// #PERF-3: what every share was read under besides its own row (a share
/// titles its root off the links, issues and agents).
#[derive(Clone, PartialEq, Eq)]
struct SharesKey {
    me: Option<String>,
    team_ids: Vec<String>,
    sessions: gpui::EntityId,
}

/// #PERF-3: each session's share, kept per sessions write: a write derives
/// the shares of the rows it names, never every row.
#[derive(Default)]
struct Shares {
    key: Option<SharesKey>,
    /// The `sessions`, `agents`, `session_issues` and `issues` revisions the
    /// shares are current to (#PERF-10: each write kind re-derives only
    /// the shares it names).
    revisions: [u64; 4],
    /// Every link: id → (session, issue) (a deleted link still names its
    /// session).
    links: HashMap<String, (String, String)>,
    /// Each session's share.
    shares: HashMap<String, SessionShare>,
    /// Moves only when a share did: a sessions write that
    /// moved neither (a stamp, a digest's plain message) folds nothing.
    generation: u64,
    /// The fold's session list, patched in place per write (never cloned),
    /// and each id's place in it.
    listed: Vec<NeedsYouSessionInput>,
    place: HashMap<String, usize>,
}

impl Shares {
    /// `id`'s entry in the fold's session list follows its share.
    fn place_share(&mut self, id: &str) {
        let input = self.shares.get(id).and_then(|share| share.as_ref()).map(|(input, _)| input.clone());
        match (self.place.get(id).copied(), input) {
            (Some(at), Some(input)) => self.listed[at] = input,
            (None, Some(input)) => {
                self.place.insert(id.to_string(), self.listed.len());
                self.listed.push(input);
            }
            (Some(at), None) => {
                self.place.remove(id);
                self.listed.swap_remove(at);
                if let Some(moved) = self.listed.get(at) {
                    self.place.insert(moved.id.clone(), at);
                }
            }
            (None, None) => {}
        }
    }
}

thread_local! {
    static SHARES: std::cell::RefCell<Shares> = Default::default();
}

/// The shares brought up to the store; answers their generation.
fn shares_generation(me: Option<&str>, cx: &App) -> u64 {
    let collections = Store::global(cx).collections();
    let sessions = collections.sessions.read(cx);
    let agents = collections.agents.read(cx);
    let links = collections.session_issues.read(cx);
    let issues = collections.issues.read(cx);
    let team_ids = crate::session_data::synced_team_ids(cx);
    // A whole read only where no row says what moved: the first one, another
    // store or viewer, the synced teams themselves (which sessions
    // count as personal), or a change log that no longer reaches back.
    let key = SharesKey { me: me.map(str::to_string), team_ids: team_ids.clone(), sessions: collections.sessions.entity_id() };
    let revisions = [sessions.revision(), agents.revision(), links.revision(), issues.revision()];
    let ids = |keys: Vec<&sync::protocol::RowKey>| -> Vec<String> {
        keys.into_iter()
            .filter_map(|key| match key {
                sync::protocol::RowKey::Single(id) => Some(id.clone()),
                _ => None,
            })
            .collect()
    };
    SHARES.with(|cache| {
        let cache = &mut *cache.borrow_mut();
        let changed = (cache.key.as_ref() == Some(&key))
            .then(|| {
                Some((
                    ids(sessions.changed_since(cache.revisions[0])?),
                    ids(agents.changed_since(cache.revisions[1])?),
                    ids(links.changed_since(cache.revisions[2])?),
                    ids(issues.changed_since(cache.revisions[3])?),
                ))
            })
            .flatten();
        let share_of = |row: &domain::rows::SessionRow| session_share(row, &team_ids, me, cx);
        match changed {
            Some((written_sessions, written_agents, written_links, written_issues)) => {
                let mut stale: std::collections::HashSet<String> = written_sessions.into_iter().collect();
                // An agent's name titles its conversations.
                if !written_agents.is_empty() {
                    let written: std::collections::HashSet<&str> = written_agents.iter().map(String::as_str).collect();
                    stale.extend(sessions.iter().filter(|row| row.agent_id.as_deref().is_some_and(|agent| written.contains(agent))).map(|row| row.id.clone()));
                }
                // A link (before and after the write) titles its session.
                for id in &written_links {
                    if let Some((session, _)) = cache.links.remove(id) {
                        stale.insert(session);
                    }
                    if let Some(link) = links.get(id) {
                        cache.links.insert(id.clone(), (link.session_id.clone(), link.issue_id.clone()));
                        stale.insert(link.session_id.clone());
                    }
                }
                // …and so does every issue it links.
                if !written_issues.is_empty() {
                    let written: std::collections::HashSet<&str> = written_issues.iter().map(String::as_str).collect();
                    let linking: Vec<String> = cache.links.values().filter(|(_, issue)| written.contains(issue.as_str())).map(|(session, _)| session.clone()).collect();
                    stale.extend(linking);
                }
                let mut moved = false;
                for id in stale {
                    let share = sessions.get(&id).and_then(share_of);
                    if cache.shares.get(&id) != Some(&share) {
                        moved = true;
                        cache.shares.insert(id.clone(), share);
                        cache.place_share(&id);
                    }
                }
                if moved {
                    cache.generation += 1;
                }
            }
            None => {
                let _span = tracing::trace_span!("needs_you.shares_whole").entered();
                cache.shares = sessions.iter().map(|row| (row.id.clone(), share_of(row))).collect();
                cache.links = links.iter().map(|link| (link.id.clone(), (link.session_id.clone(), link.issue_id.clone()))).collect();
                cache.listed.clear();
                cache.place.clear();
                let ids: Vec<String> = sessions.iter().map(|row| row.id.clone()).collect();
                for id in ids {
                    cache.place_share(&id);
                }
                cache.generation += 1;
            }
        }
        cache.key = Some(key);
        cache.revisions = revisions;
        cache.generation
    })
}

/// The fold's sessions and their waiting cards (tests).
#[cfg(test)]
fn session_inputs(cx: &App) -> (Vec<NeedsYouSessionInput>, Vec<NeedsYouMessageInput>) {
    with_input(0, cx, |input| (input.sessions.clone(), input.messages.clone()))
}

/// THE fold's input off the store, lent to `f`: the session list is the
/// kept one (#PERF-3), the waiting cards read off the shares.
fn with_input<R>(now: i64, cx: &App, f: impl FnOnce(&NeedsYouInput) -> R) -> R {
    let me = crate::queries::active_account(cx).map(|account| account.user_id);
    shares_generation(me.as_deref(), cx);
    let group_chat_ids = crate::session_data::group_chat_ids(cx);
    let input = SHARES.with(|cache| {
        let cache = &mut *cache.borrow_mut();
        let messages: Vec<NeedsYouMessageInput> = cache
            .listed
            .iter()
            .filter_map(|session| cache.shares.get(&session.id))
            .filter_map(|share| share.as_ref())
            .flat_map(|(_, waiting)| waiting.iter().cloned())
            .collect();
        NeedsYouInput { now, me, sessions: std::mem::take(&mut cache.listed), messages, group_chat_ids }
    });
    let answer = f(&input);
    SHARES.with(|cache| cache.borrow_mut().listed = input.sessions);
    answer
}

#[derive(Clone, PartialEq, Eq)]
struct RowsKey {
    /// The shares' generation (the sessions, the agents that name them, the
    /// links and issues that title them, the synced teams).
    shares: u64,
    /// #EXP-1990: the team agents' group chats (an agent row naming one
    /// moves no share).
    group_chat_ids: Vec<String>,
    /// The ages move with the minute.
    minute: i64,
}

#[derive(Default)]
struct RowsMemo(Option<(RowsKey, Rc<Vec<NeedsYouRow>>)>);

impl gpui::Global for RowsMemo {}

/// THE rows, ONE read over every member team and the viewer's personal home
/// (nav-badges.json NEEDS YOU: never team by team, so an ask mirrored into
/// the Assistant's chat is one row with its origin), memoised per store
/// change and minute: the rail asks every frame.
pub(crate) fn rows_in_all_teams(cx: &mut App) -> Rc<Vec<NeedsYouRow>> {
    if Store::try_global(cx).is_none() {
        return Rc::new(Vec::new());
    }
    let now = crate::session_data::now_ms();
    // #PERF-3: a sessions write folds again only when it moved a share of
    // the input (a session's row as the fold reads it, its waiting cards).
    let me = crate::queries::active_account(cx).map(|account| account.user_id);
    let shares = tracing::trace_span!("needs_you.shares").in_scope(|| shares_generation(me.as_deref(), cx));
    let key = RowsKey {
        shares,
        group_chat_ids: crate::session_data::group_chat_ids(cx),
        minute: now / 60_000,
    };
    if let Some((cached, rows)) = &cx.default_global::<RowsMemo>().0 {
        if *cached == key {
            let rows = rows.clone();
            return still_waiting(rows, cx);
        }
    }
    let _span = tracing::trace_span!("needs_you.fold").entered();
    let rows = Rc::new(with_input(now, cx, |input| {
        // #EXP-2293 (needs-you.json): a plan row's meta = its counts line.
        let mut rows = needs_you(input);
        domain::decision_card::with_plan_counts(&mut rows, &input.messages);
        rows
    }));
    cx.global_mut::<RowsMemo>().0 = Some((key, rows.clone()));
    still_waiting(rows, cx)
}

/// needs-you.json LIST: a card whose full message is already answered is no
/// row, whatever its digest still says (#EXP-2776: the digest can lag).
fn still_waiting(rows: Rc<Vec<NeedsYouRow>>, cx: &App) -> Rc<Vec<NeedsYouRow>> {
    let messages = Store::global(cx).collections().messages.read(cx);
    let answered = |row: &NeedsYouRow| messages.get(&row.message_id).is_some_and(|message| message.answered_at.is_some());
    if !rows.iter().any(answered) {
        return rows;
    }
    Rc::new(rows.iter().filter(|row| !answered(row)).cloned().collect())
}

/// THE counts (`nav_badges::needs_you_counts`): the total (the rail's Needs
/// you, the app icon) and each member team's share (its row): a row counts
/// in its session's team; the Assistant's and the installs waiting for this
/// install's approval (#EXP-1950) in none.
pub(crate) fn counts(cx: &mut App) -> domain::nav_badges::NeedsYouCounts {
    let rows = rows_in_all_teams(cx);
    let teams = crate::session_data::synced_team_ids(cx);
    let of_rows: Vec<Option<String>> = rows.iter().map(|row| crate::session_data::session(&row.session_id, cx).and_then(|session| session.team_id)).collect();
    domain::nav_badges::needs_you_counts(
        of_rows.iter().map(Option::as_deref),
        teams.iter().map(String::as_str),
        crate::install_approval::pending_count(cx),
    )
}

/// A press opens the chat by `opens` (needs-you.json): a plan = its Plan tab on
/// that plan, a card = the Conversation scrolled to it (THE waiting chip's way).
pub(crate) fn open_row(row: &NeedsYouRow, window: &mut Window, cx: &mut App) {
    match row.opens {
        NeedsYouOpens::Plan => {
            crate::plan_page::open(&row.session_id, &row.message_id, window, cx);
            return;
        }
        NeedsYouOpens::Card => crate::session_chat::request_chat_card(&row.root_id, &row.message_id, cx),
    }
    let screen = crate::navigation::session_screen_for(&row.root_id, cx);
    crate::navigation::navigate(window, cx, screen);
}

/// One entry: its row and its whole card (`None` = not here: not synced yet,
/// a private mirror, a locked one).
pub(crate) struct Entry {
    pub row: NeedsYouRow,
    pub card: Option<SessionChatRow>,
    pub team_id: Option<String>,
    pub team: Option<RowTeam>,
}

/// The rows with their cards, each read by its own message.
fn entries(rows: &[NeedsYouRow], cx: &mut App) -> Vec<Entry> {
    let marks = crate::chats_view::team_marks(cx);
    let messages = Store::global(cx).collections().messages.read(cx);
    rows.iter()
        .map(|row| {
            let team_id = crate::session_data::session(&row.session_id, cx).and_then(|session| session.team_id);
            Entry {
                row: row.clone(),
                card: messages.get(&row.message_id).and_then(domain::session_tree::ask_card_row),
                team: crate::chats_view::row_team(&marks, team_id.as_deref()).cloned(),
                team_id,
            }
        })
        .collect()
}

/// THE list (needs-you.json LIST): one reading column of THE decision cards,
/// else THE EmptyState.
pub(crate) fn needs_you_list(entries: Vec<Entry>, images: &Entity<ImageCache>, window: &Window, cx: &mut App) -> AnyElement {
    if entries.is_empty() {
        return crate::controls::empty_state(Icon::new(registry::NAV_NEEDS_YOU), NEEDS_YOU.copy.empty.clone(), None, cx).into_any_element();
    }
    let cards: Vec<AnyElement> = entries
        .into_iter()
        .map(|Entry { row, card, team_id, team }| {
            let entry = ListEntry {
                age: row.age.clone(),
                lead: team.map(|team| crate::user_avatar::team_avatar_of(team.image, NEEDS_YOU.layout.team_mark)),
                open: Rc::new({
                    let row = row.clone();
                    move |window: &mut Window, cx: &mut App| open_row(&row, window, cx)
                }),
            };
            let card = match card {
                Some(card) => {
                    let text = crate::session_chat::ChatText::team(team_id.as_deref()).answering(true);
                    crate::dock::sheet_host(|| crate::decision_card::list_card(&card, &row.chat, entry, &text, images, window, cx))
                }
                None => {
                    let kind = if row.kind == NeedsYouKind::Plan { DecisionKind::Plan } else { DecisionKind::Question };
                    crate::decision_card::list_shell(&row.message_id, kind, &row.title, &row.chat, entry, cx)
                }
            };
            v_flex()
                .id(SharedString::from(format!("{}-{}", NEEDS_YOU.test_ids.row, row.message_id)))
                .w_full()
                .min_w_0()
                .child(card)
                .into_any_element()
        })
        .collect();
    v_flex().id(SharedString::from(NEEDS_YOU.test_ids.list.clone())).w_full().min_w_0().gap(px(NEEDS_YOU.layout.gap)).children(cards).into_any_element()
}

/// THE page in the content card (no header, wide).
pub struct NeedsYouView {
    nav: Entity<Navigation>,
    scroll: ScrollHandle,
    /// #EXP-1950: the installs waiting for approval, or this install waiting.
    install_trust: Entity<crate::install_approval::InstallTrustSurface>,
    /// The cards' pictures.
    images: Entity<ImageCache>,
    _subscriptions: Vec<Subscription>,
}

impl NeedsYouView {
    pub fn new(window: &mut Window, cx: &mut gpui::Context<Self>) -> Self {
        let nav = nav_for_window(window, cx);
        let mut subscriptions = vec![cx.observe(&nav, |_, _, cx| cx.notify())];
        subscriptions.extend(crate::session_data::observe_session_collections(cx));
        subscriptions.push(cx.observe_global::<crate::install_approval::InstallTrustTick>(|_, cx| cx.notify()));
        let install_trust = gpui::AppContext::new(cx, |cx| crate::install_approval::InstallTrustSurface::new(window, cx));
        let transport = crate::queries::attachment_transport(cx);
        let images = gpui::AppContext::new(cx, |_| ImageCache::new(transport));
        subscriptions.push(cx.observe(&images, |_, _, cx| cx.notify()));
        Self { nav, scroll: ScrollHandle::new(), install_trust, images, _subscriptions: subscriptions }
    }
}

impl Render for NeedsYouView {
    fn render(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) -> impl IntoElement {
        let _span = tracing::trace_span!("render", view = "NeedsYouView").entered();
        let ready = Store::try_global(cx).is_some_and(|store| store.collections().sessions.read(cx).is_ready());
        // #EXP-1950 (web needs-you.tsx): the installs waiting for this
        // install's approval sit on top; this install waiting shows its code.
        // Either one replaces the empty list's EmptyState.
        let trust = crate::install_approval::snapshot(cx);
        let trust_shown = trust.as_ref().is_some_and(|trust| trust.waiting() || !trust.rows.is_empty());
        let column: Option<AnyElement> = if ready {
            crate::tab_probe::content("needs-you", window);
            // #EXP-2027: every member team's rows.
            let rows = rows_in_all_teams(cx);
            (!(rows.is_empty() && trust_shown)).then(|| {
                let entries = entries(&rows, cx);
                needs_you_list(entries, &self.images, window, cx)
            })
        } else {
            // Skeletons, never "Loading…" (feedback-states.json).
            Some(crate::feedback::skeleton_rows("needs-you-skeleton", crate::feedback::SKELETON_ROWS, crate::settings::SETTINGS_ROW_H, cx).into_any_element())
        };
        let content = v_flex().min_w_0().gap_3().when(trust_shown, |this| this.child(self.install_trust.clone())).children(column);
        v_flex()
            .size_full()
            .child(crate::scroll_pane::page_scaffold_with("needs-you-scroll", &self.scroll, content, COLUMN_W, window, cx))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_waiting_kinds_feed_the_fold() {
        assert!(is_waiting_kind(Some(&serde_json::json!({ "kind": "plan" }))));
        assert!(is_waiting_kind(Some(&serde_json::json!({ "kind": "ask" }))));
        assert!(!is_waiting_kind(Some(&serde_json::json!({ "kind": "surface" }))));
        assert!(!is_waiting_kind(None));
    }
}

#[cfg(test)]
mod incremental_tests {
    use serde_json::json;
    use sync::protocol::RowKey;
    use sync::Store;

    fn write(rows: serde_json::Value, cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            let sessions = Store::global(cx).collections().sessions.clone();
            sessions.update(cx, |c, cx| {
                for row in rows.as_array().unwrap() {
                    let row: domain::rows::SessionRow = serde_json::from_value(row.clone()).unwrap();
                    c.seed(sync::ShapeRow::key(&row), row);
                }
                cx.notify();
            });
        });
    }

    fn session(id: &str, root: Option<&str>, team: &str, extra: serde_json::Value) -> serde_json::Value {
        let mut row = json!({"id": id, "team_id": team, "root_id": root.unwrap_or(id), "parent_id": root, "status": "idle", "user_id": "u1", "title": format!("Chat {id}")});
        for (key, value) in extra.as_object().unwrap() {
            row[key] = value.clone();
        }
        row
    }

    fn seed<T: sync::ShapeRow + serde::de::DeserializeOwned>(collection: &gpui::Entity<sync::Collection<T>>, rows: serde_json::Value, cx: &mut gpui::App) {
        collection.update(cx, |c, cx| {
            for row in rows.as_array().unwrap() {
                let row: T = serde_json::from_value(row.clone()).unwrap();
                c.seed(sync::ShapeRow::key(&row), row);
            }
            cx.notify();
        });
    }

    /// #PERF-3: the shares kept per sessions write equal a whole read of
    /// the store after every kind of write.
    #[gpui::test]
    fn incremental_shares_equal_a_full_read(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            let store = Store::open(cx, None, None);
            cx.set_global(store);
        });
        cx.update(|cx| {
            let c = Store::global(cx).collections().clone();
            seed(&c.teams, json!([{"id": "t1", "name": "One", "slug": "one"}, {"id": "t2", "name": "Two", "slug": "two"}]), cx);
        });
        let rows: Vec<serde_json::Value> = (0..30)
            .flat_map(|n| {
                let root = format!("r{n:02}");
                let child = session(&format!("c{n:02}"), Some(&root), "t1", json!({"busy": n % 2 == 0}));
                [session(&root, None, if n % 7 == 0 { "t2" } else { "t1" }, json!({})), child]
            })
            .collect();
        write(serde_json::Value::Array(rows), cx);
        let both = |cx: &mut gpui::TestAppContext| {
            cx.update(|cx| {
                // The kept list's order is its own (the fold keys every
                // lookup by id): compared as sets.
                let sorted = |(mut team, mut messages): (Vec<domain::needs_you::NeedsYouSessionInput>, Vec<domain::needs_you::NeedsYouMessageInput>)| {
                    team.sort_by(|a, b| a.id.cmp(&b.id));
                    messages.sort_by(|a, b| a.id.cmp(&b.id));
                    (team, messages)
                };
                let incremental = sorted(super::session_inputs(cx));
                super::SHARES.with(|cache| *cache.borrow_mut() = Default::default());
                let full = sorted(super::session_inputs(cx));
                (incremental, full)
            })
        };
        let (a, b) = both(cx);
        assert_eq!(a, b);
        for (what, rows) in [
            ("an update", json!([session("c03", Some("r03"), "t1", json!({"status": "running", "busy": true}))])),
            ("an insert", json!([session("r40", None, "t1", json!({})), session("c40", Some("r40"), "t1", json!({}))])),
            ("a move between trees", json!([session("c05", Some("r06"), "t1", json!({}))])),
            ("a team move", json!([session("r08", None, "t2", json!({})), session("r07", None, "t1", json!({}))])),
        ] {
            write(rows, cx);
            let (a, b) = both(cx);
            assert_eq!(a, b, "after {what}");
        }
        cx.update(|cx| {
            let sessions = Store::global(cx).collections().sessions.clone();
            sessions.update(cx, |c, cx| {
                c.remove_for_test(&RowKey::Single("c09".into()));
                c.remove_for_test(&RowKey::Single("r10".into()));
                cx.notify();
            });
        });
        let (a, b) = both(cx);
        assert_eq!(a, b, "after deletes");
        assert!(a.0.iter().all(|row| row.id != "c09" && row.id != "r10"));
        // #PERF-10: the writes that title a share: an agent renamed, links
        // added and removed, an issue renamed, a team renamed.
        let with = |cx: &mut gpui::TestAppContext, f: &dyn Fn(&sync::Collections, &mut gpui::App)| {
            cx.update(|cx| {
                let c = Store::global(cx).collections().clone();
                f(&c, cx);
            })
        };
        with(cx, &|c, cx| {
            seed(&c.agents, json!([{"id": "a1", "team_id": "t1", "name": "Reviewer"}]), cx);
            seed(&c.boards, json!([{"id": "b1", "team_id": "t1", "name": "App", "slug": "app", "prefix": "APP"}]), cx);
            seed(&c.issues, json!([{"id": "i1", "board_id": "b1", "number": 1, "identifier": "APP-1", "title": "Crash", "status": "in_progress"}]), cx);
        });
        write(json!([session("r11", None, "t1", json!({"agent_id": "a1"}))]), cx);
        let (a, b) = both(cx);
        assert_eq!(a, b, "after the setup");
        let steps: Vec<(&str, Box<dyn Fn(&sync::Collections, &mut gpui::App)>)> = vec![
            ("an agent renamed", Box::new(|c, cx| seed(&c.agents, json!([{"id": "a1", "team_id": "t1", "name": "Senior reviewer"}]), cx))),
            ("a link added", Box::new(|c, cx| seed(&c.session_issues, json!([{"id": "l1", "session_id": "r12", "issue_id": "i1", "created_at": "2026-11-12T09:00:00.000Z"}]), cx))),
            ("an issue renamed", Box::new(|c, cx| seed(&c.issues, json!([{"id": "i1", "board_id": "b1", "number": 1, "identifier": "APP-1", "title": "Crash on launch", "status": "done"}]), cx))),
            ("a link removed", Box::new(|c, cx| c.session_issues.update(cx, |l, cx| {
                l.remove_for_test(&RowKey::Single("l1".into()));
                cx.notify();
            }))),
            ("a team renamed", Box::new(|c, cx| seed(&c.teams, json!([{"id": "t1", "name": "Uno", "slug": "one"}]), cx))),
        ];
        for (what, step) in steps {
            with(cx, &*step);
            let (a, b) = both(cx);
            assert_eq!(a, b, "after {what}");
        }
    }

    /// needs-you.json LIST (#EXP-2776): the digest can lag behind its
    /// message; a card whose own message is answered is no row and counts
    /// nowhere, with the digest unmoved.
    #[gpui::test]
    fn a_card_answered_on_its_message_is_no_row(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            let store = Store::open(cx, None, None);
            cx.set_global(store);
            let c = Store::global(cx).collections().clone();
            seed(&c.teams, json!([{"id": "t1", "name": "One", "slug": "one"}]), cx);
        });
        let wait = |id: &str, at: &str| json!({"id": id, "authorKind": "agent", "body": "", "card": {"kind": "plan", "title": id}, "createdAt": at, "answeredAt": null});
        write(json!([session("a", None, "t1", json!({"digest": {"waits": [wait("p2", "2026-11-08T11:00:00Z"), wait("p1", "2026-11-08T10:00:00Z")]}}))]), cx);
        let shown = |cx: &mut gpui::TestAppContext| cx.update(|cx| super::rows_in_all_teams(cx).iter().map(|row| row.message_id.clone()).collect::<Vec<_>>());
        assert_eq!(shown(cx), ["p2", "p1"]);
        cx.update(|cx| {
            let c = Store::global(cx).collections().clone();
            seed(&c.messages, json!([{"id": "p2", "session_id": "a", "author_kind": "agent", "body": "", "card": {"kind": "plan", "title": "p2"}, "created_at": "2026-11-08T11:00:00Z", "answered_at": "2026-11-08T11:05:00Z"}]), cx);
        });
        assert_eq!(shown(cx), ["p1"]);
        assert_eq!(cx.update(|cx| super::counts(cx).total), 1);
    }

    /// nav-badges.json NEEDS YOU: ONE read: an ask mirrored into the
    /// Assistant's chat counts once, in its origin's team; the Assistant's
    /// own in no team; another member's home never.
    #[gpui::test]
    fn the_counts_take_each_row_once_in_its_own_team(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            let store = Store::open(cx, None, None);
            cx.set_global(store);
            let c = Store::global(cx).collections().clone();
            seed(&c.teams, json!([{"id": "t1", "name": "One", "slug": "one"}, {"id": "t2", "name": "Two", "slug": "two"}]), cx);
        });
        let wait = |id: &str, card: serde_json::Value| json!({"id": id, "authorKind": "agent", "body": "Asks: Ship it?", "card": card, "createdAt": "2026-11-08T10:00:00Z", "answeredAt": null});
        let question = json!({"kind": "question", "question": "Ship it?", "options": [{"label": "Yes"}]});
        write(
            json!([
                session("a", None, "t1", json!({"digest": {"waits": [wait("qa", question.clone())]}})),
                session("b", None, "t2", json!({"digest": {"waits": [wait("qb", question.clone())]}})),
                session("home", None, "personal", json!({"user_id": null, "digest": {"waits": [
                    wait("mirror", json!({"kind": "ask", "sessionId": "a", "messageId": "qa"})),
                    wait("own", question.clone()),
                ]}})),
            ]),
            cx,
        );
        let counts = cx.update(|cx| super::counts(cx));
        // Nobody is signed in here: no home at all.
        assert_eq!((counts.total, counts.teams["t1"], counts.teams["t2"]), (2, 1, 1));
        // The home's rows, as the signed-in viewer's share reads them.
        let team_ids = vec!["t1".to_string(), "t2".to_string()];
        let home: domain::rows::SessionRow = serde_json::from_value(json!({"id": "home", "team_id": "personal", "user_id": "u1"})).unwrap();
        assert!(crate::session_data::in_teams_or_personal(&home, &team_ids, Some("u1")));
        assert!(!crate::session_data::in_teams_or_personal(&home, &team_ids, Some("u2")));
        assert!(!crate::session_data::in_teams_or_personal(&home, &[], Some("u1")));
    }
}
