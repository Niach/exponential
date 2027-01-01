//! #EXP-2547 (P6a of #EXP-2408): the session tree's Chats list, held in
//! Rust. A `SessionIndex` keeps the synced rows the list reads (sessions,
//! their issue links and issues, each session's digest, the viewer's read
//! marks, the pull requests, the members' and devices' names); the view
//! model feeds it the rows that changed since its last call
//! ([`session_index_apply`]) and a recompute is ONE call with a small query
//! ([`session_index_chats`], [`session_index_badges`]).
//!
//! The rules are `domain`'s (`session_tree::partition_chats`,
//! `chats::chat_list`, `nav_badges::chats_badge`, the row badges), composed
//! the way the Android Chats model composed its Kotlin ports: the list's
//! rows with their words (`chat_row_word`), what an idle row waits on
//! (`session_waiting`), its wall and its device's name.
//!
//! The index is a HANDLE (an `i64`), not a UniFFI object: an object's
//! methods ride UniFFI's JNA path on Android (~30 µs a call), the top-level
//! exports ride `DcFast` (#EXP-2500). `session_index_drop` frees it.
//!
//! A digest crosses as the synced `sessions.digest` cell, verbatim (the
//! text Room holds; the core parses it once per change). Nothing else is
//! JSON (#EXP-2480).
//!
//! The answer reuses what the caller holds: [`DcChatsList`] names, per row,
//! either the row of the caller's last list it equals (`keep`) or a fresh
//! row, so a tick or a one-row change crosses one row, not the list.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, LazyLock, Mutex};

use domain::chats as c;
use domain::nav_badges::{self, CountBadgeTone};
use domain::rows::{MessageRow, SessionIssueRow, SessionReadRow, SessionRow, SessionWatch};
use domain::session_tree as t;

use crate::{guard, int, DcError, DcResult};

// ── the rows ─────────────────────────────────────────────────────────────

/// A `sessions` row as the list reads it.
#[derive(Clone, Debug, Default, PartialEq, uniffi::Record)]
pub struct DcChatSession {
    pub id: String,
    pub team_id: String,
    pub parent_id: Option<String>,
    /// The tree's root (the row's own id for a root).
    pub root_id: String,
    pub user_id: String,
    pub status: String,
    pub busy: bool,
    pub needs_input: bool,
    /// `sessions.blocked` (`None` = not blocked).
    pub blocked: Option<DcBlocked>,
    pub title: Option<String>,
    pub device_id: Option<String>,
    pub agent_id: Option<String>,
    pub app_id: Option<String>,
    pub created_at: String,
    pub updated_at: String,
    /// `sessions.watching` (#NEW-49).
    pub watching: Vec<DcWatch>,
}

/// The fields of `sessions.blocked` the list reads.
#[derive(Clone, Debug, Default, PartialEq, Eq, uniffi::Record)]
pub struct DcBlocked {
    pub kind: Option<String>,
    pub resume_since: Option<String>,
}

/// One `sessions.watching` entry.
#[derive(Clone, Debug, Default, PartialEq, Eq, uniffi::Record)]
pub struct DcWatch {
    pub id: String,
    pub kind: String,
    pub subject_id: Option<String>,
    pub label: String,
}

/// A `session_issues` row (key: `session_id` + `issue_id`).
#[derive(Clone, Debug, Default, PartialEq, uniffi::Record)]
pub struct DcSessionLink {
    pub session_id: String,
    pub issue_id: String,
    pub sort_order: f64,
}

/// An issue a link names (only its title's parts).
#[derive(Clone, Debug, Default, PartialEq, Eq, uniffi::Record)]
pub struct DcLinkIssue {
    pub id: String,
    pub identifier: String,
    pub title: String,
}

/// The viewer's `session_reads` row (key: `session_id`).
#[derive(Clone, Debug, Default, PartialEq, Eq, uniffi::Record)]
pub struct DcSessionRead {
    pub session_id: String,
    pub read_at: String,
    pub archived_at: Option<String>,
}

/// A `pull_requests` row as a chat row reads it (its lead, dim and word).
#[derive(Clone, Debug, Default, PartialEq, Eq, uniffi::Record)]
pub struct DcChatPr {
    pub id: String,
    pub team_id: Option<String>,
    pub root_session_id: Option<String>,
    pub state: String,
    pub base_pull_request_id: Option<String>,
}

/// A session's `sessions.digest` cell (the list's messages), verbatim.
#[derive(Clone, Debug, Default, PartialEq, Eq, uniffi::Record)]
pub struct DcChatDigest {
    pub session_id: String,
    pub digest: Option<String>,
}

/// A name by id: a member (a teammate's preview line) or a device (a
/// wall's `{device}`; only a non-blank label).
#[derive(Clone, Debug, Default, PartialEq, Eq, uniffi::Record)]
pub struct DcNamed {
    pub id: String,
    pub name: String,
}

macro_rules! table_patch {
    ($($(#[$doc:meta])* $name:ident: $row:ty;)*) => {$(
        $(#[$doc])*
        #[derive(Clone, Debug, Default, PartialEq, uniffi::Record)]
        pub struct $name {
            /// The table is exactly `rows` (everything held before goes).
            pub reset: bool,
            /// The new and the changed rows.
            pub rows: Vec<$row>,
            /// The keys that left the table.
            pub removed: Vec<String>,
        }
    )*};
}

table_patch! {
    /// One table's patch ([`DcSessionIndexPatch`]): `sessions`, by id.
    DcChatSessionsPatch: DcChatSession;
    /// `session_issues`, by `session_id` + U+001F + `issue_id`.
    DcSessionLinksPatch: DcSessionLink;
    /// The issues, by id.
    DcLinkIssuesPatch: DcLinkIssue;
    /// `session_reads`, by session id.
    DcSessionReadsPatch: DcSessionRead;
    /// `pull_requests`, by id.
    DcChatPrsPatch: DcChatPr;
    /// The digests, by session id.
    DcChatDigestsPatch: DcChatDigest;
    /// The members' names by user id, or the devices' by device id.
    DcNamedPatch: DcNamed;
}

/// What changed since the index's last call; `None` = unchanged. A patch
/// that removes a key the index does not hold fails WHOLE with
/// [`DcError::Stale`] (nothing applied): the caller resends every table.
#[derive(Clone, Debug, Default, PartialEq, uniffi::Record)]
pub struct DcSessionIndexPatch {
    /// The viewer (a teammate's preview line names its author).
    pub viewer: Option<DcViewer>,
    pub sessions: Option<DcChatSessionsPatch>,
    pub links: Option<DcSessionLinksPatch>,
    pub issues: Option<DcLinkIssuesPatch>,
    pub reads: Option<DcSessionReadsPatch>,
    pub pull_requests: Option<DcChatPrsPatch>,
    pub digests: Option<DcChatDigestsPatch>,
    pub members: Option<DcNamedPatch>,
    pub devices: Option<DcNamedPatch>,
}

/// The viewer, when it changes (`id` `None` = signed out).
#[derive(Clone, Debug, Default, PartialEq, Eq, uniffi::Record)]
pub struct DcViewer {
    pub id: Option<String>,
}

/// A link's key: `session_id`, U+001F, `issue_id`.
fn session_link_key(session_id: &str, issue_id: &str) -> String {
    format!("{session_id}\u{1f}{issue_id}")
}

// ── the answers ──────────────────────────────────────────────────────────

/// #EXP-1388: the chats, or the Archived page.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, uniffi::Enum)]
pub enum DcChatListView {
    #[default]
    List,
    Archived,
}

/// What a list recompute asks: the page, the clock and the viewer.
#[derive(Clone, Debug, Default, PartialEq, Eq, uniffi::Record)]
pub struct DcChatsQuery {
    pub view: DcChatListView,
    pub now_ms: i64,
    pub utc_offset_minutes: i32,
    /// The `generation` of the list the caller holds (0 = none): its rows
    /// may be kept by index.
    pub base: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum DcChatsGroupKey {
    NeedsYou,
    Running,
    Recent,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum DcChatLead {
    NeedsYou,
    Working,
    Open,
    Merged,
    Waiting,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum DcChatPreviewKind {
    Working,
    Question,
    Plan,
    You,
    Member,
    Agent,
    Picture,
    Surface,
    New,
    Compact,
    Empty,
    Locked,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum DcChatRowWord {
    Stack,
    ReadyToMerge,
    Merged,
    Question,
    Wall,
    Waiting,
}

/// One row of the Chats list (chats.json `listCases`).
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DcChatRow {
    pub session_id: String,
    pub team_id: String,
    pub title: String,
    pub device_id: Option<String>,
    pub group: DcChatsGroupKey,
    pub lead: DcChatLead,
    pub preview_kind: DcChatPreviewKind,
    pub preview_text: String,
    pub activity_at: String,
    pub time: String,
    pub unread_count: i64,
    pub needs_you: bool,
    pub busy: bool,
    pub word: Option<DcChatRowWord>,
    /// #NEW-49: what the idle row waits on.
    pub waiting: Option<String>,
    /// #FEED-263: the row's wall and its device's name.
    pub wall_kind: Option<String>,
    pub wall_device: Option<String>,
    pub dim: bool,
}

/// The list: row `i` is the caller's previous row `keep[i]` when that is
/// `>= 0`, else the next of `fresh`.
#[derive(Clone, Debug, Default, PartialEq, Eq, uniffi::Record)]
pub struct DcChatsList {
    /// Name this list in the next query's `base`.
    pub generation: i64,
    pub keep: Vec<i32>,
    pub fresh: Vec<DcChatRow>,
    /// #EXP-1388: the archived chats (the Archived entry).
    pub archived: i64,
}

/// A count badge (nav-badges.json).
#[derive(Clone, Debug, Default, PartialEq, Eq, uniffi::Record)]
pub struct DcRowBadge {
    /// The root session (an empty id for the Chats tab's own badge).
    pub session_id: String,
    pub count: i64,
    pub attention: bool,
}

/// The Chats tab's badge (`chatsBadge`) and every conversation's row badge
/// (`rowBadge` of each root that shows one: chats, agents' and apps'
/// conversations).
#[derive(Clone, Debug, Default, PartialEq, Eq, uniffi::Record)]
pub struct DcChatsBadges {
    pub chats: DcRowBadge,
    pub rows: Vec<DcRowBadge>,
}

// ── the held rows ────────────────────────────────────────────────────────

/// Rows by key; a removal swaps the last row in (no rule reads the order).
struct Table<T> {
    rows: Vec<T>,
    at: HashMap<String, usize>,
}

impl<T> Default for Table<T> {
    fn default() -> Self {
        Self { rows: Vec::new(), at: HashMap::new() }
    }
}

impl<T> Table<T> {
    fn upsert(&mut self, key: String, row: T) {
        match self.at.get(&key) {
            Some(&i) => self.rows[i] = row,
            None => {
                self.at.insert(key, self.rows.len());
                self.rows.push(row);
            }
        }
    }

    fn remove(&mut self, key: &str, key_of: impl Fn(&T) -> String) {
        let Some(i) = self.at.remove(key) else { return };
        self.rows.swap_remove(i);
        if i < self.rows.len() {
            self.at.insert(key_of(&self.rows[i]), i);
        }
    }

    fn clear(&mut self) {
        self.rows.clear();
        self.at.clear();
    }
}

/// A session and its times, parsed once.
struct Session {
    row: SessionRow,
    updated_ms: i64,
}

#[derive(Default)]
struct Held {
    sessions: Table<Session>,
    links: Table<SessionIssueRow>,
    issues: Table<t::TreeIssue>,
    reads: Table<SessionReadRow>,
    prs: Table<DcChatPr>,
    /// Session id → its digest (parsed the first time a rule reads it).
    digests: HashMap<String, Digest>,
    members: HashMap<String, String>,
    devices: HashMap<String, String>,
    me: Option<String>,
    /// Bumped by every applied patch.
    version: u64,
    /// The rows derived at `version` (the clock never enters).
    derived: Option<Derived>,
    /// The last list answered, by generation.
    last: (i64, Vec<c::ChatRow>),
    generation: i64,
}

/// What the rows say before the clock: every chat root's facts (list
/// order), their rows once a list asks, and every root's row badge.
struct Derived {
    version: u64,
    facts: Vec<Fact>,
    /// `facts`' rows (derived on the first list at this version).
    rows: Option<Vec<c::ChatRow>>,
    badges: Vec<DcRowBadge>,
}

/// One chat root before the clock.
struct Fact {
    /// The root's and its newest session's index in `sessions`.
    root: usize,
    activity: usize,
    key: t::ChatsListKey,
    activity_ms: i64,
    archived: bool,
    unread: bool,
    unread_count: usize,
    needs_you: bool,
    busy: bool,
}

fn ms(iso: Option<&str>) -> i64 {
    iso.filter(|iso| !iso.is_empty()).and_then(t::iso_ms).unwrap_or(0)
}

fn non_empty(value: Option<String>) -> Option<String> {
    value.filter(|value| !value.is_empty())
}

impl From<DcChatSession> for Session {
    fn from(s: DcChatSession) -> Self {
        let updated_ms = ms(Some(&s.updated_at));
        let blocked = s.blocked.map(|b| {
            let mut object = serde_json::Map::new();
            if let Some(kind) = b.kind {
                object.insert("kind".into(), kind.into());
            }
            if let Some(since) = b.resume_since {
                object.insert("resumeSince".into(), since.into());
            }
            serde_json::Value::Object(object)
        });
        let row = SessionRow {
            id: s.id,
            team_id: Some(s.team_id),
            parent_id: non_empty(s.parent_id),
            root_id: Some(s.root_id),
            agent_id: non_empty(s.agent_id),
            app_id: non_empty(s.app_id),
            user_id: Some(s.user_id),
            device_id: non_empty(s.device_id),
            status: Some(s.status),
            busy: s.busy,
            needs_input: s.needs_input,
            blocked,
            title: s.title,
            watching: s
                .watching
                .into_iter()
                .map(|w| SessionWatch { id: w.id, kind: w.kind, subject_id: w.subject_id, label: w.label, ..SessionWatch::default() })
                .collect(),
            created_at: Some(s.created_at),
            updated_at: Some(s.updated_at),
            ..SessionRow::default()
        };
        Session { row, updated_ms }
    }
}

fn link_row(link: DcSessionLink) -> SessionIssueRow {
    SessionIssueRow {
        id: session_link_key(&link.session_id, &link.issue_id),
        session_id: link.session_id,
        issue_id: link.issue_id,
        team_id: None,
        source: None,
        added_by: None,
        added_by_session_id: None,
        sort_order: Some(link.sort_order),
        created_at: None,
        updated_at: None,
    }
}

/// A session's digest cell, parsed on first read: a root's always (its
/// preview, unread count, badge), a child's only when a row names it (an
/// idle root's wait).
struct Digest {
    text: Option<String>,
    rows: std::cell::OnceCell<Vec<MessageRow>>,
}

impl Digest {
    fn rows(&self, session_id: &str) -> &[MessageRow] {
        self.rows.get_or_init(|| digest_rows(session_id, self.text.as_deref()))
    }
}

/// `chats::digest_messages` over the cell's text, moving each field out of
/// the parse (no second copy of every body and card).
fn digest_rows(session_id: &str, text: Option<&str>) -> Vec<MessageRow> {
    let Some(digest) = text.and_then(|text| serde_json::from_str::<c::ConversationDigest>(text).ok()) else {
        return Vec::new();
    };
    let c::ConversationDigest { first, preview, waiting, waits, agent_at, agent_times, .. } = digest;
    let mut out: Vec<MessageRow> = Vec::with_capacity(4 + waits.len() + agent_times.len());
    // Kept agent messages by instant (a multiset: two may share a time).
    let mut counted: HashMap<i64, usize> = HashMap::new();
    for m in [first, preview, waiting].into_iter().flatten().chain(waits) {
        if out.iter().any(|kept| kept.id == m.id) {
            continue;
        }
        let event = m.card.as_ref().and_then(|card| card.get("kind")).and_then(serde_json::Value::as_str) == Some("event");
        if m.author_kind == "agent" && !event {
            *counted.entry(ms(Some(&m.created_at))).or_default() += 1;
        }
        let seal = m.seal.or_else(|| m.locked.as_deref().and_then(domain::sealed::SealState::from_status));
        out.push(MessageRow {
            id: m.id,
            session_id: session_id.to_string(),
            author_kind: Some(m.author_kind),
            author_id: m.author_id,
            author_session_id: m.author_session_id,
            body: Some(m.body),
            card: m.card,
            answered_at: m.answered_at,
            created_at: Some(m.created_at),
            seal,
            ..MessageRow::default()
        });
    }
    let bare = |id: String, created_at: String, card: Option<serde_json::Value>| MessageRow {
        id,
        session_id: session_id.to_string(),
        author_kind: Some("agent".to_string()),
        body: Some(String::new()),
        card,
        created_at: Some(created_at),
        ..MessageRow::default()
    };
    for (index, time) in agent_times.into_iter().enumerate() {
        if let Some(kept) = counted.get_mut(&ms(Some(&time))).filter(|kept| **kept > 0) {
            *kept -= 1;
            continue;
        }
        out.push(bare(format!("digest:{session_id}:{index}"), time, None));
    }
    if let Some(agent_at) = agent_at.filter(|agent_at| !agent_at.is_empty()) {
        out.push(bare(format!("digest:{session_id}:agent"), agent_at, Some(serde_json::json!({ "kind": "event" }))));
    }
    out
}

fn stale(what: impl std::fmt::Display) -> DcError {
    DcError::Stale { reason: format!("session index: {what}") }
}

impl Held {
    fn check(&self, patch: &DcSessionIndexPatch) -> DcResult<()> {
        fn gone<T>(removed: &[String], reset: bool, holds: impl Fn(&str) -> bool) -> DcResult<()> {
            match removed.iter().find(|key| reset || !holds(key)) {
                Some(key) => Err(stale(format_args!("no row {key} to remove"))),
                None => Ok(()),
            }
        }
        let p = patch;
        if let Some(x) = &p.sessions {
            gone::<()>(&x.removed, x.reset, |k| self.sessions.at.contains_key(k))?;
        }
        if let Some(x) = &p.links {
            gone::<()>(&x.removed, x.reset, |k| self.links.at.contains_key(k))?;
        }
        if let Some(x) = &p.issues {
            gone::<()>(&x.removed, x.reset, |k| self.issues.at.contains_key(k))?;
        }
        if let Some(x) = &p.reads {
            gone::<()>(&x.removed, x.reset, |k| self.reads.at.contains_key(k))?;
        }
        if let Some(x) = &p.pull_requests {
            gone::<()>(&x.removed, x.reset, |k| self.prs.at.contains_key(k))?;
        }
        if let Some(x) = &p.digests {
            gone::<()>(&x.removed, x.reset, |k| self.digests.contains_key(k))?;
        }
        if let Some(x) = &p.members {
            gone::<()>(&x.removed, x.reset, |k| self.members.contains_key(k))?;
        }
        if let Some(x) = &p.devices {
            gone::<()>(&x.removed, x.reset, |k| self.devices.contains_key(k))?;
        }
        Ok(())
    }

    fn apply(&mut self, patch: DcSessionIndexPatch) -> DcResult<()> {
        self.check(&patch)?;
        let DcSessionIndexPatch { viewer, sessions, links, issues, reads, pull_requests, digests, members, devices } = patch;
        let touched = viewer.is_some()
            || sessions.is_some()
            || links.is_some()
            || issues.is_some()
            || reads.is_some()
            || pull_requests.is_some()
            || digests.is_some()
            || members.is_some()
            || devices.is_some();
        if let Some(viewer) = viewer {
            self.me = viewer.id;
        }
        if let Some(p) = sessions {
            if p.reset {
                self.sessions.clear();
            }
            for key in &p.removed {
                self.sessions.remove(key, |s| s.row.id.clone());
            }
            for row in p.rows {
                self.sessions.upsert(row.id.clone(), Session::from(row));
            }
        }
        if let Some(p) = links {
            if p.reset {
                self.links.clear();
            }
            for key in &p.removed {
                self.links.remove(key, |l| l.id.clone());
            }
            for row in p.rows {
                let row = link_row(row);
                self.links.upsert(row.id.clone(), row);
            }
        }
        if let Some(p) = issues {
            if p.reset {
                self.issues.clear();
            }
            for key in &p.removed {
                self.issues.remove(key, |i| i.id.clone());
            }
            for i in p.rows {
                self.issues.upsert(i.id.clone(), t::TreeIssue { id: i.id, identifier: i.identifier, title: i.title, parent_id: None });
            }
        }
        if let Some(p) = reads {
            if p.reset {
                self.reads.clear();
            }
            for key in &p.removed {
                self.reads.remove(key, |r| r.session_id.clone());
            }
            for r in p.rows {
                self.reads.upsert(
                    r.session_id.clone(),
                    SessionReadRow { session_id: r.session_id, read_at: Some(r.read_at), archived_at: r.archived_at, ..SessionReadRow::default() },
                );
            }
        }
        if let Some(p) = pull_requests {
            if p.reset {
                self.prs.clear();
            }
            for key in &p.removed {
                self.prs.remove(key, |pr| pr.id.clone());
            }
            for pr in p.rows {
                self.prs.upsert(pr.id.clone(), pr);
            }
        }
        if let Some(p) = digests {
            if p.reset {
                self.digests.clear();
            }
            for key in &p.removed {
                self.digests.remove(key);
            }
            for d in p.rows {
                self.digests.insert(d.session_id, Digest { text: d.digest, rows: std::cell::OnceCell::new() });
            }
        }
        for (table, patch) in [(&mut self.members, members), (&mut self.devices, devices)] {
            let Some(p) = patch else { continue };
            if p.reset {
                table.clear();
            }
            for key in &p.removed {
                table.remove(key);
            }
            for named in p.rows {
                table.insert(named.id, named.name);
            }
        }
        if touched {
            self.version += 1;
        }
        Ok(())
    }

    /// The facts at this version (derived once per version).
    fn derived(&mut self) -> &mut Derived {
        if self.derived.as_ref().is_none_or(|d| d.version != self.version) {
            let derived = self.derive_facts();
            self.derived = Some(derived);
        }
        self.derived.as_mut().expect("derived")
    }

    /// Every root's state, activity, unread and archive, and the row
    /// badges: what the badges read (no title, no preview, no word).
    fn derive_facts(&self) -> Derived {
        let reads: HashMap<&str, &SessionReadRow> = self.reads.rows.iter().map(|r| (r.session_id.as_str(), r)).collect();
        let mut by_root: HashMap<&str, Vec<usize>> = HashMap::with_capacity(self.sessions.rows.len());
        for (i, s) in self.sessions.rows.iter().enumerate() {
            by_root.entry(s.row.root_id_or_self()).or_default().push(i);
        }
        let no_messages: Vec<MessageRow> = Vec::new();
        let mut facts = Vec::new();
        let mut badges = Vec::new();
        for (index, root) in self.sessions.rows.iter().enumerate().filter(|(_, s)| s.row.is_root()) {
            let alone = [index];
            let tree: &[usize] = by_root.get(root.row.id.as_str()).map_or(&alone[..], Vec::as_slice);
            let session = |i: &usize| &self.sessions.rows[*i];
            let own: &[MessageRow] = self.digests.get(&root.row.id).map_or(&no_messages[..], |d| d.rows(&root.row.id));
            let read = reads.get(root.row.id.as_str());
            // `rowBadges` reads an unparsable mark as -1, `partitionChats` as 0.
            let read_ms = read.and_then(|r| r.read_at.as_deref()).filter(|at| !at.is_empty()).and_then(t::iso_ms);
            let mut unread_count = 0usize;
            let mut newest_agent: Option<i64> = None;
            for m in own.iter().filter(|m| m.author_kind.as_deref() == Some("agent") && m.card_kind() != Some("event")) {
                let at = ms(m.created_at.as_deref());
                unread_count += usize::from(at > read_ms.unwrap_or(-1));
                newest_agent = Some(newest_agent.map_or(at, |n| n.max(at)));
            }
            // The row badge (Android `Chats.rowBadges`): an agent's and an
            // app's conversation read their own root alone.
            let mine_only = root.row.is_agent() || root.row.is_app_editor();
            let asks = tree.iter().map(session).any(|s| t::session_asks(&s.row) && (!mine_only || s.row.id == root.row.id));
            if asks || unread_count > 0 {
                let badge = nav_badges::row_badge(unread_count, asks);
                badges.push(DcRowBadge {
                    session_id: root.row.id.clone(),
                    count: int(badge.count),
                    attention: badge.tone == CountBadgeTone::Attention,
                });
            }
            if mine_only {
                continue;
            }
            let live = || tree.iter().map(session).filter(|s| !s.row.is_ended());
            let needs_you = live().any(|s| t::session_asks(&s.row));
            let busy = live().any(|s| s.row.busy);
            let running = live().any(|s| s.row.is_queued() || s.row.busy);
            let mut activity = index;
            for &i in tree {
                if self.sessions.rows[i].updated_ms > self.sessions.rows[activity].updated_ms {
                    activity = i;
                }
            }
            let key = if needs_you {
                t::ChatsListKey::NeedsYou
            } else if running {
                t::ChatsListKey::Running
            } else {
                t::ChatsListKey::Recent
            };
            let unread = newest_agent.is_some_and(|newest| newest > read.map_or(-1, |_| read_ms.unwrap_or(0)));
            let archived = !needs_you && read.is_some_and(|r| r.archived_at.as_deref().is_some_and(|at| !at.is_empty()));
            facts.push(Fact {
                root: index,
                activity,
                key,
                activity_ms: self.sessions.rows[activity].updated_ms,
                archived,
                unread,
                unread_count,
                needs_you,
                busy,
            });
        }
        // Newest activity first, then by id (both the groups and the list).
        let id = |f: &Fact| self.sessions.rows[f.root].row.id.as_str();
        facts.sort_by(|a, b| b.activity_ms.cmp(&a.activity_ms).then_with(|| id(a).cmp(id(b))));
        badges.sort_by(|a, b| a.session_id.cmp(&b.session_id));
        Derived { version: self.version, facts, badges, rows: None }
    }

    /// Each fact's row (its title, preview, lead, word, wait and wall).
    fn derive_rows(&self, facts: &[Fact]) -> Vec<c::ChatRow> {
        let me = self.me.as_deref();
        let links: Vec<&SessionIssueRow> = self.links.rows.iter().collect();
        // The messages a title reads: every listed root's, and the live
        // children's of a root whose wait names them (a child's digest is
        // parsed only then).
        let mut messages: Vec<&MessageRow> = Vec::new();
        for fact in facts {
            let root = &self.sessions.rows[fact.root].row;
            if let Some(d) = self.digests.get(&root.id) {
                messages.extend(d.rows(&root.id));
            }
        }
        let waits: HashSet<&str> =
            facts.iter().filter(|f| !f.busy && !f.needs_you).map(|f| self.sessions.rows[f.root].row.id.as_str()).collect();
        for s in &self.sessions.rows {
            if s.row.parent_id.as_deref().is_some_and(|parent| waits.contains(parent)) && !s.row.is_ended() {
                if let Some(d) = self.digests.get(&s.row.id) {
                    messages.extend(d.rows(&s.row.id));
                }
            }
        }
        let titles = domain::session_title::TitleIndex::new(&links, &self.issues.rows, &messages);
        let mut by_root: HashMap<&str, Vec<&SessionRow>> = HashMap::with_capacity(self.sessions.rows.len());
        for s in &self.sessions.rows {
            by_root.entry(s.row.root_id_or_self()).or_default().push(&s.row);
        }
        let visible: HashSet<&str> = self.sessions.rows.iter().map(|s| s.row.id.as_str()).collect();
        let mut pr_by_root: HashMap<&str, Vec<&DcChatPr>> = HashMap::new();
        let mut pr_by_team: HashMap<&str, Vec<t::StackPr>> = HashMap::new();
        for pr in &self.prs.rows {
            if let Some(root) = pr.root_session_id.as_deref() {
                pr_by_root.entry(root).or_default().push(pr);
            }
            if let Some(team) = pr.team_id.as_deref() {
                pr_by_team.entry(team).or_default().push(stack_pr(pr));
            }
        }
        let no_messages: Vec<MessageRow> = Vec::new();
        facts
            .iter()
            .map(|fact| {
                let root = &self.sessions.rows[fact.root].row;
                let alone = [root];
                let tree: &[&SessionRow] = by_root.get(root.id.as_str()).map_or(&alone[..], Vec::as_slice);
                let (needs_you, busy) = (fact.needs_you, fact.busy);
                let wall = t::tree_wall(tree);
                // The Android model's rule: what a row neither busy nor asking waits on.
                let waiting =
                    (!busy && !needs_you).then(|| t::session_waiting_in(root, tree.iter().copied(), |child| titles.title(child))).flatten();
                let prs = pr_by_root.get(root.id.as_str()).map_or(&[][..], Vec::as_slice);
                let states: Vec<&str> = prs.iter().map(|pr| pr.state.as_str()).collect();
                let in_stack = !prs.is_empty() && {
                    let own: Vec<t::StackPr> = prs.iter().map(|pr| stack_pr(pr)).collect();
                    let team = root.team_id.as_deref().and_then(|team| pr_by_team.get(team)).map_or(&[][..], Vec::as_slice);
                    t::chat_in_stack(&own, team)
                };
                let word = t::chat_row_word_waiting(states.iter().copied(), busy, needs_you, in_stack, wall.is_some(), waiting.is_some());
                let mark = t::chat_row_mark_state(needs_you, busy);
                let lead = match mark {
                    t::SessionState::NeedsYou => c::ChatLead::NeedsYou,
                    t::SessionState::Working => c::ChatLead::Working,
                    _ => match t::chat_row_lead_pr(states.iter().copied()) {
                        Some(t::PrLead::Open) => c::ChatLead::Open,
                        Some(t::PrLead::Merged) => c::ChatLead::Merged,
                        None => c::ChatLead::Waiting,
                    },
                };
                let dim = mark == t::SessionState::Idle && !states.is_empty() && states.iter().all(|s| *s == "merged");
                let own: &[MessageRow] = self.digests.get(&root.id).map_or(&no_messages[..], |d| d.rows(&root.id));
                let own_refs: Vec<&MessageRow> = own.iter().collect();
                let preview = c::chat_preview(&root.id, &own_refs, needs_you, busy, Some(&visible), me, Some(&self.members));
                let wall_device = wall.as_ref().and_then(|w| w.device_id.as_deref()).and_then(|id| self.devices.get(id)).cloned();
                c::ChatRow {
                    session_id: root.id.clone(),
                    team_id: root.team_id.clone().unwrap_or_default(),
                    title: titles.title(root),
                    device_id: root.device_id.clone(),
                    group: fact.key,
                    lead,
                    preview,
                    activity_at: self.sessions.rows[fact.activity].row.updated_at.clone().unwrap_or_default(),
                    time: String::new(),
                    unread_count: fact.unread_count,
                    needs_you,
                    busy,
                    word,
                    waiting,
                    wall: wall.map(|w| t::TreeWall { device_id: wall_device, ..w }),
                    dim,
                }
            })
            .collect()
    }

    /// The facts the groups keep at `now_ms` (Recent's window), in list
    /// order, with their index.
    fn kept(facts: &[Fact], now_ms: i64) -> impl Iterator<Item = (usize, &Fact)> {
        let rules = t::CHATS_LIST.recent;
        let window = rules.hours * 60 * 60 * 1000;
        let mut recent = 0usize;
        facts.iter().enumerate().filter(move |(_, fact)| {
            if fact.key != t::ChatsListKey::Recent {
                return true;
            }
            let index = recent;
            recent += 1;
            index < rules.max || now_ms - fact.activity_ms <= window
        })
    }

    fn chats(&mut self, q: DcChatsQuery) -> DcChatsList {
        let base = q.base;
        let derived = self.derived();
        let mut derived = std::mem::replace(derived, Derived { version: 0, facts: Vec::new(), rows: None, badges: Vec::new() });
        if derived.rows.is_none() {
            derived.rows = Some(self.derive_rows(&derived.facts));
        }
        let all = derived.rows.as_ref().expect("rows");
        let want_archived = q.view == DcChatListView::Archived;
        let mut archived = 0usize;
        let mut rows: Vec<c::ChatRow> = Vec::new();
        for (i, fact) in Self::kept(&derived.facts, q.now_ms) {
            archived += usize::from(fact.archived);
            if fact.archived != want_archived {
                continue;
            }
            let mut out = all[i].clone();
            // #EXP-2973: a row without a message has no time.
            if out.preview.kind != c::ChatPreviewKind::Empty {
                out.time = c::chat_time_label_ms(fact.activity_ms, q.now_ms, q.utc_offset_minutes);
            }
            rows.push(out);
        }
        self.derived = Some(derived);
        let reuse = base != 0 && base == self.last.0;
        let previous: HashMap<&str, usize> =
            if reuse { self.last.1.iter().enumerate().map(|(i, row)| (row.session_id.as_str(), i)).collect() } else { HashMap::new() };
        let mut keep = Vec::with_capacity(rows.len());
        let mut fresh = Vec::new();
        for row in &rows {
            match previous.get(row.session_id.as_str()).filter(|&&i| self.last.1[i] == *row) {
                Some(&i) => keep.push(i32::try_from(i).unwrap_or(i32::MAX)),
                None => {
                    keep.push(-1);
                    fresh.push(dc_row(row));
                }
            }
        }
        self.generation += 1;
        self.last = (self.generation, rows);
        DcChatsList { generation: self.generation, keep, fresh, archived: int(archived) }
    }

    fn badges(&mut self, now_ms: i64) -> DcChatsBadges {
        let derived = self.derived();
        // `chatsBadge`: a kept row that needs the viewer, or an unread one
        // outside the archive (`archived` is never set on the former).
        // Always muted (#EXP-2666).
        let count = Self::kept(&derived.facts, now_ms).filter(|(_, fact)| fact.needs_you || (fact.unread && !fact.archived)).count();
        DcChatsBadges {
            chats: DcRowBadge { session_id: String::new(), count: int(count), attention: false },
            rows: derived.badges.clone(),
        }
    }
}

fn stack_pr(pr: &DcChatPr) -> t::StackPr {
    t::StackPr { id: pr.id.clone(), state: pr.state.clone(), base_pull_request_id: pr.base_pull_request_id.clone() }
}

fn dc_row(row: &c::ChatRow) -> DcChatRow {
    DcChatRow {
        session_id: row.session_id.clone(),
        team_id: row.team_id.clone(),
        title: row.title.clone(),
        device_id: row.device_id.clone(),
        group: match row.group {
            t::ChatsListKey::NeedsYou => DcChatsGroupKey::NeedsYou,
            t::ChatsListKey::Running => DcChatsGroupKey::Running,
            t::ChatsListKey::Recent => DcChatsGroupKey::Recent,
        },
        lead: match row.lead {
            c::ChatLead::NeedsYou => DcChatLead::NeedsYou,
            c::ChatLead::Working => DcChatLead::Working,
            c::ChatLead::Open => DcChatLead::Open,
            c::ChatLead::Merged => DcChatLead::Merged,
            c::ChatLead::Waiting => DcChatLead::Waiting,
        },
        preview_kind: match row.preview.kind {
            c::ChatPreviewKind::Working => DcChatPreviewKind::Working,
            c::ChatPreviewKind::Question => DcChatPreviewKind::Question,
            c::ChatPreviewKind::Plan => DcChatPreviewKind::Plan,
            c::ChatPreviewKind::You => DcChatPreviewKind::You,
            c::ChatPreviewKind::Member => DcChatPreviewKind::Member,
            c::ChatPreviewKind::Agent => DcChatPreviewKind::Agent,
            c::ChatPreviewKind::Picture => DcChatPreviewKind::Picture,
            c::ChatPreviewKind::Surface => DcChatPreviewKind::Surface,
            c::ChatPreviewKind::New => DcChatPreviewKind::New,
            c::ChatPreviewKind::Compact => DcChatPreviewKind::Compact,
            c::ChatPreviewKind::Empty => DcChatPreviewKind::Empty,
            c::ChatPreviewKind::Locked => DcChatPreviewKind::Locked,
        },
        preview_text: row.preview.text.clone(),
        activity_at: row.activity_at.clone(),
        time: row.time.clone(),
        unread_count: int(row.unread_count),
        needs_you: row.needs_you,
        busy: row.busy,
        word: row.word.map(|word| match word {
            t::ChatRowWord::Stack => DcChatRowWord::Stack,
            t::ChatRowWord::ReadyToMerge => DcChatRowWord::ReadyToMerge,
            t::ChatRowWord::Merged => DcChatRowWord::Merged,
            t::ChatRowWord::Question => DcChatRowWord::Question,
            t::ChatRowWord::Wall => DcChatRowWord::Wall,
            t::ChatRowWord::Waiting => DcChatRowWord::Waiting,
        }),
        waiting: row.waiting.clone(),
        wall_kind: row.wall.as_ref().map(|w| w.kind.clone()),
        wall_device: row.wall.as_ref().and_then(|w| w.device_id.clone()),
        dim: row.dim,
    }
}

// ── the handles ──────────────────────────────────────────────────────────

static INDEXES: LazyLock<Mutex<(i64, HashMap<i64, Arc<Mutex<Held>>>)>> = LazyLock::new(Mutex::default);

fn index(handle: i64) -> DcResult<Arc<Mutex<Held>>> {
    let indexes = INDEXES.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    indexes.1.get(&handle).cloned().ok_or_else(|| stale(format_args!("no index {handle}")))
}

fn with<R>(handle: i64, f: impl FnOnce(&mut Held) -> DcResult<R>) -> DcResult<R> {
    guard(|| {
        let index = index(handle)?;
        // A panic while holding the lock is caught by `guard`; the rows stay usable.
        let mut held = index.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        f(&mut held)
    })
}

/// A new, empty index: its handle (never 0).
#[uniffi::export]
pub fn session_index_new() -> DcResult<i64> {
    guard(|| {
        let mut indexes = INDEXES.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        indexes.0 += 1;
        let handle = indexes.0;
        indexes.1.insert(handle, Arc::default());
        Ok(handle)
    })
}

/// Frees the index: whether it held one.
#[uniffi::export]
pub fn session_index_drop(handle: i64) -> DcResult<bool> {
    guard(|| Ok(INDEXES.lock().unwrap_or_else(std::sync::PoisonError::into_inner).1.remove(&handle).is_some()))
}

/// Applies the rows that changed since the last call: the index's data
/// version (unchanged when the patch changes nothing).
#[uniffi::export]
pub fn session_index_apply(handle: i64, patch: DcSessionIndexPatch) -> DcResult<i64> {
    with(handle, |held| {
        held.apply(patch)?;
        Ok(i64::try_from(held.version).unwrap_or(i64::MAX))
    })
}

/// The Chats list (Android `Chats.chatList` over `SessionTree.partitionChats`,
/// every team): roots by activity, each with its lead, preview, time,
/// unread count, word, wait and wall; the archived count.
#[uniffi::export]
pub fn session_index_chats(handle: i64, query: DcChatsQuery) -> DcResult<DcChatsList> {
    with(handle, |held| Ok(held.chats(query)))
}

/// The Chats tab's badge (`chatsBadge`) and every root's row badge.
#[uniffi::export]
pub fn session_index_badges(handle: i64, now_ms: i64) -> DcResult<DcChatsBadges> {
    with(handle, |held| Ok(held.badges(now_ms)))
}
