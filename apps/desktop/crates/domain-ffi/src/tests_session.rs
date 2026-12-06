//! #EXP-2547: the session index against the stateless rules it composes.
//!
//! The reference below is the Android Chats model as it was (its Kotlin
//! ports are the twins of these `domain` functions): `partitionChats` over
//! every team, each listed row's wait, word and wall, then `chatList`, the
//! Chats tab's badge (`chatsBadge`) and the row badges. The index must give
//! the same answers for the same rows, whatever patches brought it there:
//! the fixtures' trees (chat-list.json `cases`, `recentCases`; chats.json
//! `previewCases` through a digest) and a generated corpus patched step by
//! step.

use std::collections::{HashMap, HashSet};

use domain::chats as c;
use domain::nav_badges;
use domain::rows::{MessageRow, SessionIssueRow, SessionReadRow, SessionRow};
use domain::session_tree as t;
use serde_json::{json, Value};

use crate::session_index::*;

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../../packages/domain-contract/fixtures/");

fn fixture(name: &str) -> Value {
    let path = format!("{FIXTURES}{name}");
    serde_json::from_str(&std::fs::read_to_string(&path).unwrap_or_else(|err| panic!("{path}: {err}"))).expect("fixture parses")
}

fn iso_ms(iso: &str) -> i64 {
    domain::instant::parse_instant(iso).expect("an instant")
}

/// Everything the index is fed, as plain rows.
#[derive(Clone, Default)]
struct World {
    sessions: Vec<DcChatSession>,
    links: Vec<DcSessionLink>,
    issues: Vec<DcLinkIssue>,
    reads: Vec<DcSessionRead>,
    prs: Vec<DcChatPr>,
    digests: Vec<DcChatDigest>,
    members: Vec<DcNamed>,
    devices: Vec<DcNamed>,
    me: Option<String>,
}

fn whole(world: &World) -> DcSessionIndexPatch {
    DcSessionIndexPatch {
        viewer: Some(DcViewer { id: world.me.clone() }),
        sessions: Some(DcChatSessionsPatch { reset: true, rows: world.sessions.clone(), removed: vec![] }),
        links: Some(DcSessionLinksPatch { reset: true, rows: world.links.clone(), removed: vec![] }),
        issues: Some(DcLinkIssuesPatch { reset: true, rows: world.issues.clone(), removed: vec![] }),
        reads: Some(DcSessionReadsPatch { reset: true, rows: world.reads.clone(), removed: vec![] }),
        pull_requests: Some(DcChatPrsPatch { reset: true, rows: world.prs.clone(), removed: vec![] }),
        digests: Some(DcChatDigestsPatch { reset: true, rows: world.digests.clone(), removed: vec![] }),
        members: Some(DcNamedPatch { reset: true, rows: world.members.clone(), removed: vec![] }),
        devices: Some(DcNamedPatch { reset: true, rows: world.devices.clone(), removed: vec![] }),
    }
}

// ── the reference: the stateless rules, composed as the Android model did ──

fn session_row(s: &DcChatSession) -> SessionRow {
    let value = json!({
        "id": s.id, "team_id": s.team_id, "parent_id": s.parent_id, "root_id": s.root_id, "user_id": s.user_id,
        "status": s.status, "busy": s.busy, "needs_input": s.needs_input,
        "blocked": s.blocked.as_ref().map(|b| json!({"kind": b.kind, "resumeSince": b.resume_since})),
        "title": s.title, "device_id": s.device_id, "agent_id": s.agent_id, "app_id": s.app_id,
        "created_at": s.created_at, "updated_at": s.updated_at,
        "watching": s.watching.iter().map(|w| json!({"id": w.id, "kind": w.kind, "subjectId": w.subject_id, "label": w.label})).collect::<Vec<_>>(),
    });
    serde_json::from_value(value).expect("a session row")
}

struct Reference {
    rows: Vec<DcChatRow>,
    archived: i64,
    badge: DcRowBadge,
    row_badges: Vec<DcRowBadge>,
}

fn reference(world: &World, view: DcChatListView, now_ms: i64, offset: i32) -> Reference {
    let sessions: Vec<SessionRow> = world.sessions.iter().map(session_row).collect();
    let links: Vec<SessionIssueRow> = world
        .links
        .iter()
        .map(|l| SessionIssueRow {
            id: format!("{}:{}", l.session_id, l.issue_id),
            session_id: l.session_id.clone(),
            issue_id: l.issue_id.clone(),
            team_id: None,
            source: None,
            added_by: None,
            added_by_session_id: None,
            sort_order: Some(l.sort_order),
            created_at: None,
            updated_at: None,
        })
        .collect();
    let issues: Vec<t::TreeIssue> =
        world.issues.iter().map(|i| t::TreeIssue { id: i.id.clone(), identifier: i.identifier.clone(), title: i.title.clone(), parent_id: None }).collect();
    let messages: Vec<MessageRow> = world
        .digests
        .iter()
        .flat_map(|d| c::digest_messages(&d.session_id, d.digest.as_deref().and_then(|text| serde_json::from_str(text).ok()).as_ref()))
        .collect();
    let reads: Vec<SessionReadRow> = world
        .reads
        .iter()
        .map(|r| SessionReadRow { session_id: r.session_id.clone(), read_at: Some(r.read_at.clone()), archived_at: r.archived_at.clone(), ..SessionReadRow::default() })
        .collect();
    let s: Vec<&SessionRow> = sessions.iter().collect();
    let l: Vec<&SessionIssueRow> = links.iter().collect();
    let m: Vec<&MessageRow> = messages.iter().collect();
    let r: Vec<&SessionReadRow> = reads.iter().collect();
    let groups = t::partition_chats(t::ChatsListInput {
        sessions: &s,
        session_issues: &l,
        issues: &issues,
        messages: &m,
        team_id: None,
        reads: &r,
        now_ms: Some(now_ms),
    });
    let titles = domain::session_title::TitleIndex::new(&l, &issues, &m);
    let by_id: HashMap<&str, &SessionRow> = sessions.iter().map(|s| (s.id.as_str(), s)).collect();
    // The model's `waiting`: each listed row neither busy nor asking.
    let mut waiting: HashMap<String, String> = HashMap::new();
    for row in groups.iter().flat_map(|g| &g.rows) {
        if row.busy || row.needs_you {
            continue;
        }
        let root = by_id[row.session_id.as_str()];
        if let Some(text) = t::session_waiting_in(root, sessions.iter(), |child| titles.title(child)) {
            waiting.insert(row.session_id.clone(), text);
        }
    }
    // `words`: off the root's PRs, its team's PRs the stack context.
    let mut words: HashMap<String, t::ChatRowWord> = HashMap::new();
    let mut pr_states: HashMap<String, Vec<String>> = HashMap::new();
    for pr in &world.prs {
        if let Some(root) = &pr.root_session_id {
            pr_states.entry(root.clone()).or_default().push(pr.state.clone());
        }
    }
    let stack = |pr: &DcChatPr| t::StackPr { id: pr.id.clone(), state: pr.state.clone(), base_pull_request_id: pr.base_pull_request_id.clone() };
    for row in groups.iter().flat_map(|g| &g.rows) {
        let own: Vec<t::StackPr> = world.prs.iter().filter(|pr| pr.root_session_id.as_deref() == Some(&row.session_id)).map(stack).collect();
        let team: Vec<t::StackPr> = world.prs.iter().filter(|pr| pr.team_id.as_deref() == Some(&row.team_id)).map(stack).collect();
        let states: Vec<&str> = own.iter().map(|pr| pr.state.as_str()).collect();
        let in_stack = t::chat_in_stack(&own, &team);
        if let Some(word) =
            t::chat_row_word_waiting(states, row.busy, row.needs_you, in_stack, row.wall.is_some(), waiting.contains_key(&row.session_id))
        {
            words.insert(row.session_id.clone(), word);
        }
    }
    let members: HashMap<String, String> = world.members.iter().map(|n| (n.id.clone(), n.name.clone())).collect();
    let devices: HashMap<&str, &str> = world.devices.iter().map(|n| (n.id.as_str(), n.name.as_str())).collect();
    let visible: HashSet<&str> = sessions.iter().map(|s| s.id.as_str()).collect();
    let now = at(now_ms);
    let list = c::chat_list(c::ChatListInput {
        groups: &groups,
        messages: &m,
        reads: &r,
        pr_states: &pr_states,
        words: &words,
        view: if view == DcChatListView::Archived { c::ChatListView::Archived } else { c::ChatListView::List },
        now: &now,
        utc_offset_minutes: offset,
        visible_session_ids: Some(&visible),
        me: world.me.as_deref(),
        members: Some(&members),
    });
    let rows = list
        .rows
        .into_iter()
        .map(|mut row| {
            row.waiting = waiting.get(&row.session_id).cloned();
            let wall_device = row.wall.as_ref().and_then(|w| w.device_id.as_deref()).and_then(|id| devices.get(id)).map(|name| name.to_string());
            if let Some(wall) = row.wall.as_mut() {
                wall.device_id = wall_device;
            }
            to_dc(&row)
        })
        .collect();
    let badge = nav_badges::chats_badge(&groups, &r);
    // `rowBadges`: every root (agents' and apps' too).
    let roots: HashMap<&str, &SessionRow> = sessions.iter().filter(|s| s.is_root()).map(|s| (s.id.as_str(), s)).collect();
    let mut asking: HashSet<&str> = HashSet::new();
    for s in &sessions {
        if !t::session_asks(s) {
            continue;
        }
        let Some(root) = roots.get(s.root_id_or_self()) else { continue };
        let own = root.is_agent() || root.is_app_editor();
        if !own || s.id == root.id {
            asking.insert(root.id.as_str());
        }
    }
    let read_at: HashMap<&str, i64> = reads
        .iter()
        .map(|r| (r.session_id.as_str(), r.read_at.as_deref().filter(|at| !at.is_empty()).and_then(t::iso_ms).unwrap_or(-1)))
        .collect();
    let mut unread: HashMap<&str, usize> = HashMap::new();
    for message in &messages {
        let id = message.session_id.as_str();
        let at = message.created_at.as_deref().filter(|at| !at.is_empty()).and_then(t::iso_ms).unwrap_or(0);
        if !roots.contains_key(id)
            || message.author_kind.as_deref() != Some("agent")
            || message.card_kind() == Some("event")
            || at <= read_at.get(id).copied().unwrap_or(-1)
        {
            continue;
        }
        *unread.entry(id).or_default() += 1;
    }
    let mut ids: Vec<&str> = asking.iter().copied().chain(unread.keys().copied()).collect();
    ids.sort();
    ids.dedup();
    let row_badges = ids
        .into_iter()
        .map(|id| {
            let b = nav_badges::row_badge(unread.get(id).copied().unwrap_or(0), asking.contains(id));
            DcRowBadge { session_id: id.to_string(), count: b.count as i64, attention: b.tone == nav_badges::CountBadgeTone::Attention }
        })
        .collect();
    Reference {
        rows,
        archived: list.archived as i64,
        badge: DcRowBadge {
            session_id: String::new(),
            count: badge.count as i64,
            attention: badge.count > 0 && badge.tone == nav_badges::CountBadgeTone::Attention,
        },
        row_badges,
    }
}

fn to_dc(row: &c::ChatRow) -> DcChatRow {
    let value = serde_json::to_value(row).unwrap();
    let word = |w: t::ChatRowWord| match w {
        t::ChatRowWord::Stack => DcChatRowWord::Stack,
        t::ChatRowWord::ReadyToMerge => DcChatRowWord::ReadyToMerge,
        t::ChatRowWord::Merged => DcChatRowWord::Merged,
        t::ChatRowWord::Question => DcChatRowWord::Question,
        t::ChatRowWord::Wall => DcChatRowWord::Wall,
        t::ChatRowWord::Waiting => DcChatRowWord::Waiting,
    };
    let kind = match value["preview"]["kind"].as_str().unwrap() {
        "working" => DcChatPreviewKind::Working,
        "question" => DcChatPreviewKind::Question,
        "plan" => DcChatPreviewKind::Plan,
        "you" => DcChatPreviewKind::You,
        "member" => DcChatPreviewKind::Member,
        "agent" => DcChatPreviewKind::Agent,
        "picture" => DcChatPreviewKind::Picture,
        "surface" => DcChatPreviewKind::Surface,
        "new" => DcChatPreviewKind::New,
        "compact" => DcChatPreviewKind::Compact,
        "empty" => DcChatPreviewKind::Empty,
        "locked" => DcChatPreviewKind::Locked,
        other => panic!("preview kind {other}"),
    };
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
        preview_kind: kind,
        preview_text: row.preview.text.clone(),
        activity_at: row.activity_at.clone(),
        time: row.time.clone(),
        unread_count: row.unread_count as i64,
        needs_you: row.needs_you,
        busy: row.busy,
        word: row.word.map(word),
        waiting: row.waiting.clone(),
        wall_kind: row.wall.as_ref().map(|w| w.kind.clone()),
        wall_device: row.wall.as_ref().and_then(|w| w.device_id.clone()),
        dim: row.dim,
    }
}

// ── the index, as a caller holds it ──────────────────────────────────────

/// A caller of the index: its handle and the list it holds.
struct Caller {
    handle: i64,
    generation: i64,
    rows: Vec<DcChatRow>,
}

impl Caller {
    fn new() -> Self {
        Self { handle: session_index_new().unwrap(), generation: 0, rows: Vec::new() }
    }

    fn apply(&self, patch: DcSessionIndexPatch) {
        session_index_apply(self.handle, patch).unwrap();
    }

    /// The list, rebuilt from `keep` and `fresh` over the rows held.
    fn chats(&mut self, view: DcChatListView, now_ms: i64, offset: i32) -> (Vec<DcChatRow>, i64) {
        let list = session_index_chats(self.handle, DcChatsQuery { view, now_ms, utc_offset_minutes: offset, base: self.generation }).unwrap();
        let mut fresh = list.fresh.into_iter();
        let rows: Vec<DcChatRow> = list
            .keep
            .iter()
            .map(|&i| if i >= 0 { self.rows[i as usize].clone() } else { fresh.next().expect("a fresh row") })
            .collect();
        assert!(fresh.next().is_none(), "every fresh row is placed");
        self.generation = list.generation;
        self.rows = rows.clone();
        (rows, list.archived)
    }
}

impl Drop for Caller {
    fn drop(&mut self) {
        session_index_drop(self.handle).unwrap();
    }
}

fn assert_same(caller: &mut Caller, world: &World, now_ms: i64, what: &str) {
    for view in [DcChatListView::List, DcChatListView::Archived] {
        for offset in [0, 120, -300] {
            let want = reference(world, view, now_ms, offset);
            let (rows, archived) = caller.chats(view, now_ms, offset);
            assert_eq!(rows, want.rows, "{what}: rows ({view:?}, {offset})");
            assert_eq!(archived, want.archived, "{what}: archived");
            if view == DcChatListView::List && offset == 0 {
                let badges = session_index_badges(caller.handle, now_ms).unwrap();
                assert_eq!(badges.chats, want.badge, "{what}: chats badge");
                assert_eq!(badges.rows, want.row_badges, "{what}: row badges");
            }
        }
    }
}

// ── the fixtures' trees ──────────────────────────────────────────────────

fn opt(value: &Value, key: &str) -> Option<String> {
    value.get(key).and_then(Value::as_str).map(str::to_string)
}

fn dc_session(s: &Value) -> DcChatSession {
    let id = opt(s, "id").unwrap();
    DcChatSession {
        root_id: opt(s, "rootId").filter(|r| !r.is_empty()).unwrap_or_else(|| id.clone()),
        id,
        team_id: opt(s, "teamId").unwrap_or_default(),
        parent_id: opt(s, "parentId"),
        user_id: opt(s, "userId").unwrap_or_default(),
        status: opt(s, "status").unwrap_or_default(),
        busy: s["busy"].as_bool().unwrap_or(false),
        needs_input: s["needsInput"].as_bool().unwrap_or(false),
        blocked: s.get("blocked").filter(|b| b.is_object()).map(|b| DcBlocked { kind: opt(b, "kind"), resume_since: opt(b, "resumeSince") }),
        title: opt(s, "title"),
        device_id: opt(s, "deviceId"),
        agent_id: opt(s, "agentId"),
        app_id: opt(s, "appId"),
        created_at: opt(s, "createdAt").unwrap_or_default(),
        updated_at: opt(s, "updatedAt").unwrap_or_default(),
        watching: s["watching"]
            .as_array()
            .map(|items| {
                items
                    .iter()
                    .map(|w| DcWatch { id: opt(w, "id").unwrap_or_default(), kind: opt(w, "kind").unwrap_or_default(), subject_id: opt(w, "subjectId"), label: opt(w, "label").unwrap_or_default() })
                    .collect()
            })
            .unwrap_or_default(),
    }
}

/// A fixture's messages as the digests that hold them (every one a `waits`
/// entry: kept whole, once each).
fn digests_of(messages: &Value) -> Vec<DcChatDigest> {
    let mut by_session: Vec<(String, Vec<Value>)> = Vec::new();
    for (i, m) in messages.as_array().into_iter().flatten().enumerate() {
        let session = opt(m, "sessionId").or_else(|| opt(m, "conversationId")).unwrap_or_default();
        let mut entry = json!({
            "id": opt(m, "id").unwrap_or_else(|| format!("m-{i}")),
            "authorKind": opt(m, "authorKind").unwrap_or_default(),
            "body": opt(m, "body").unwrap_or_default(),
            "createdAt": opt(m, "createdAt").unwrap_or_default(),
        });
        for key in ["authorId", "authorSessionId", "answeredAt", "locked"] {
            if let Some(v) = opt(m, key) {
                entry[key] = json!(v);
            }
        }
        if let Some(card) = m.get("card").filter(|card| card.is_object()) {
            entry["card"] = card.clone();
        }
        match by_session.iter_mut().find(|(id, _)| *id == session) {
            Some((_, list)) => list.push(entry),
            None => by_session.push((session, vec![entry])),
        }
    }
    by_session.into_iter().map(|(session_id, waits)| DcChatDigest { session_id, digest: Some(json!({ "waits": waits }).to_string()) }).collect()
}

fn world_of(input: &Value) -> World {
    World {
        sessions: input["sessions"].as_array().into_iter().flatten().map(dc_session).collect(),
        links: input["sessionIssues"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|l| DcSessionLink { session_id: opt(l, "sessionId").unwrap(), issue_id: opt(l, "issueId").unwrap(), sort_order: l["sortOrder"].as_f64().unwrap_or(0.0) })
            .collect(),
        issues: input["issues"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|i| DcLinkIssue { id: opt(i, "id").unwrap(), identifier: opt(i, "identifier").unwrap_or_default(), title: opt(i, "title").unwrap_or_default() })
            .collect(),
        reads: input["reads"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|r| DcSessionRead { session_id: opt(r, "sessionId").unwrap(), read_at: opt(r, "readAt").unwrap_or_default(), archived_at: opt(r, "archivedAt") })
            .collect(),
        digests: digests_of(&input["messages"]),
        ..World::default()
    }
}

#[test]
fn the_fixtures_trees_list_as_the_rules_list_them() {
    let list = fixture("chat-list.json");
    let mut cases: Vec<&Value> = list["cases"].as_array().unwrap().iter().collect();
    cases.extend(list["recentCases"].as_array().unwrap());
    assert!(cases.len() > 5);
    for case in cases {
        let name = case["name"].as_str().unwrap();
        let input = &case["input"];
        let world = world_of(input);
        let now = input["now"].as_str().map(iso_ms).unwrap_or(iso_ms("2026-10-20T12:00:00.000Z"));
        let mut caller = Caller::new();
        caller.apply(whole(&world));
        assert_same(&mut caller, &world, now, name);
    }
}

/// chats.json `previewCases` through the index: the case's messages ride
/// the root's digest, its `needsYou` / `busy` a session.
#[test]
fn the_preview_cases_replay_through_the_index() {
    let chats = fixture("chats.json");
    let cases = chats["previewCases"].as_array().unwrap();
    assert!(!cases.is_empty());
    for case in cases {
        let name = case["name"].as_str().unwrap();
        let input = &case["input"];
        let root = input["rootId"].as_str().unwrap().to_string();
        let mut sessions = vec![DcChatSession {
            id: root.clone(),
            team_id: "t".into(),
            root_id: root.clone(),
            status: "idle".into(),
            busy: input["busy"].as_bool().unwrap(),
            needs_input: input["needsYou"].as_bool().unwrap(),
            created_at: "2026-10-13T10:00:00.000Z".into(),
            updated_at: "2026-10-13T10:00:00.000Z".into(),
            ..DcChatSession::default()
        }];
        // The sessions the viewer holds: the case's list, or (no list = no
        // check) every origin its messages name.
        let held: Vec<String> = match input["visibleSessionIds"].as_array() {
            Some(ids) => ids.iter().filter_map(Value::as_str).map(str::to_string).collect(),
            None => input["messages"]
                .as_array()
                .unwrap()
                .iter()
                .flat_map(|m| [m["card"]["sessionId"].as_str(), m["authorSessionId"].as_str()])
                .flatten()
                .map(str::to_string)
                .collect(),
        };
        for id in held.into_iter().filter(|id| *id != root) {
            if !sessions.iter().any(|s| s.id == id) {
                sessions.push(DcChatSession { id: id.clone(), root_id: id, status: "ended".into(), ..sessions[0].clone() });
            }
        }
        let messages: Vec<Value> =
            input["messages"].as_array().unwrap().iter().filter(|m| m["sessionId"].as_str() == Some(&root)).cloned().collect();
        let world = World {
            sessions,
            digests: digests_of(&Value::Array(messages)),
            members: input["members"].as_object().map(|m| m.iter().map(|(id, name)| DcNamed { id: id.clone(), name: name.as_str().unwrap().into() }).collect()).unwrap_or_default(),
            me: opt(input, "me"),
            ..World::default()
        };
        let mut caller = Caller::new();
        caller.apply(whole(&world));
        let (rows, _) = caller.chats(DcChatListView::List, iso_ms("2026-10-14T10:00:00.000Z"), 0);
        let row = rows.iter().find(|row| row.session_id == root).unwrap_or_else(|| panic!("{name}: the root lists"));
        let kind = serde_json::to_value(match row.preview_kind {
            DcChatPreviewKind::Working => "working",
            DcChatPreviewKind::Question => "question",
            DcChatPreviewKind::Plan => "plan",
            DcChatPreviewKind::You => "you",
            DcChatPreviewKind::Member => "member",
            DcChatPreviewKind::Agent => "agent",
            DcChatPreviewKind::Picture => "picture",
            DcChatPreviewKind::Surface => "surface",
            DcChatPreviewKind::New => "new",
            DcChatPreviewKind::Compact => "compact",
            DcChatPreviewKind::Empty => "empty",
            DcChatPreviewKind::Locked => "locked",
        })
        .unwrap();
        assert_eq!(json!({"kind": kind, "text": row.preview_text}), case["expected"], "{name}");
    }
}

// ── a generated corpus, patched step by step ─────────────────────────────

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }

    fn chance(&mut self, percent: u64) -> bool {
        self.next() % 100 < percent
    }

    fn pick<'a>(&mut self, items: &'a [&'a str]) -> &'a str {
        items[self.below(items.len())]
    }
}

const T0: i64 = 1_793_000_000_000; // 2026-10-28

/// Epoch ms → ISO (`2026-10-28T08:53:20.000Z`).
fn at(ms: i64) -> String {
    let (days, rest) = (ms.div_euclid(86_400_000), ms.rem_euclid(86_400_000));
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    let (h, m, s, milli) = (rest / 3_600_000, rest / 60_000 % 60, rest / 1000 % 60, rest % 1000);
    format!("{year:04}-{month:02}-{day:02}T{h:02}:{m:02}:{s:02}.{milli:03}Z")
}

fn gen_session(rng: &mut Rng, id: String, root: Option<&DcChatSession>) -> DcChatSession {
    let team = root.map_or_else(|| format!("team-{}", rng.below(3)), |r| r.team_id.clone());
    let blocked = rng.chance(15).then(|| DcBlocked {
        kind: Some(rng.pick(&["rate_limit", "device_offline", "unclaimed", "stuck", "usage", ""]).to_string()).filter(|k| !k.is_empty()),
        resume_since: rng.chance(30).then(|| at(T0)),
    });
    DcChatSession {
        root_id: root.map_or_else(|| id.clone(), |r| r.id.clone()),
        parent_id: root.map(|r| r.id.clone()),
        id,
        team_id: team,
        user_id: format!("u-{}", rng.below(3)),
        status: rng.pick(&["idle", "running", "queued", "ended", "idle"]).to_string(),
        busy: rng.chance(25),
        needs_input: rng.chance(20),
        blocked,
        title: rng.chance(40).then(|| format!("Title {}", rng.below(50))),
        device_id: rng.chance(70).then(|| format!("dev-{}", rng.below(4))),
        agent_id: (root.is_none() && rng.chance(8)).then(|| format!("agent-{}", rng.below(3))),
        app_id: (root.is_none() && rng.chance(5)).then(|| "app-1".to_string()),
        created_at: at(T0 - rng.below(40) as i64 * 3_600_000),
        updated_at: at(T0 - rng.below(30 * 24) as i64 * 3_600_000 + rng.below(60) as i64 * 60_000),
        watching: if rng.chance(15) {
            vec![DcWatch { id: "w1".into(), kind: rng.pick(&["pr_checks", "session", "at"]).into(), subject_id: Some("s-1".into()), label: format!("PR #{}", rng.below(9)) }]
        } else {
            vec![]
        },
    }
}

fn gen_digest(rng: &mut Rng, session: &str, serial: usize) -> DcChatDigest {
    let message = |rng: &mut Rng, slot: usize| {
        let kind = rng.pick(&["agent", "user", "agent", "system"]);
        let mut m = json!({
            "id": format!("{session}-m{slot}-{serial}"),
            "authorKind": kind,
            "body": rng.pick(&["Done: **shipped** the [fix](https://x)", "", "/compact", "Here:\n<a2ui>\nroot = Text(text=\"x\")\n</a2ui>", "Asks: Ship it?", "# Plan\n\n- one", "plain"]),
            "createdAt": at(T0 - rng.below(48) as i64 * 1_800_000),
        });
        if rng.chance(25) {
            m["card"] = match rng.below(5) {
                0 => json!({"kind": "question", "question": "Ship **both**?"}),
                1 => json!({"kind": "plan", "plan": "Fold the composer"}),
                2 => json!({"kind": "ask", "sessionId": "s-1"}),
                3 => json!({"kind": "picture"}),
                _ => json!({"kind": "action", "name": "save"}),
            };
        }
        if kind == "user" && rng.chance(50) {
            m["authorId"] = json!(format!("u-{}", rng.below(3)));
        }
        if rng.chance(10) {
            m["answeredAt"] = json!(at(T0));
        }
        if rng.chance(5) {
            m["locked"] = json!(rng.pick(&["noKey", "unreadable"]));
        }
        m
    };
    let mut digest = json!({});
    for (slot, key) in ["first", "preview", "waiting"].into_iter().enumerate() {
        if rng.chance(60) {
            digest[key] = message(rng, slot);
        }
    }
    if rng.chance(30) {
        digest["waits"] = json!((0..rng.below(3)).map(|i| message(rng, 10 + i)).collect::<Vec<_>>());
    }
    let times: Vec<String> = (0..rng.below(6)).map(|_| at(T0 - rng.below(48) as i64 * 1_800_000)).collect();
    digest["agentTimes"] = json!(times);
    if rng.chance(50) {
        digest["agentAt"] = json!(at(T0 - rng.below(48) as i64 * 1_800_000));
    }
    DcChatDigest { session_id: session.to_string(), digest: (!rng.chance(5)).then(|| digest.to_string()) }
}

fn gen_world(rng: &mut Rng, roots: usize) -> World {
    let mut world = World { me: Some("u-0".into()), ..World::default() };
    for r in 0..roots {
        let root = gen_session(rng, format!("s-{r}"), None);
        let children = rng.below(4);
        let root_ref = root.clone();
        world.sessions.push(root);
        for k in 0..children {
            world.sessions.push(gen_session(rng, format!("s-{r}-{k}"), Some(&root_ref)));
        }
    }
    for (i, s) in world.sessions.clone().iter().enumerate() {
        if rng.chance(85) {
            world.digests.push(gen_digest(rng, &s.id, i));
        }
        if s.parent_id.is_none() && rng.chance(50) {
            world.reads.push(DcSessionRead {
                session_id: s.id.clone(),
                read_at: if rng.chance(5) { String::new() } else { at(T0 - rng.below(48) as i64 * 1_800_000) },
                archived_at: rng.chance(15).then(|| at(T0)),
            });
        }
        if rng.chance(20) {
            let issue = format!("i-{}", rng.below(10));
            world.links.push(DcSessionLink { session_id: s.id.clone(), issue_id: issue, sort_order: rng.below(3) as f64 });
        }
        if s.parent_id.is_none() && rng.chance(25) {
            world.prs.push(DcChatPr {
                id: format!("pr-{i}"),
                team_id: Some(s.team_id.clone()),
                root_session_id: Some(s.id.clone()),
                state: rng.pick(&["open", "merged", "closed"]).into(),
                base_pull_request_id: rng.chance(30).then(|| format!("pr-{}", rng.below(i + 1))),
            });
        }
    }
    world.links.sort_by(|a, b| (&a.session_id, &a.issue_id).cmp(&(&b.session_id, &b.issue_id)));
    world.links.dedup_by(|a, b| a.session_id == b.session_id && a.issue_id == b.issue_id);
    world.issues = (0..8).map(|i| DcLinkIssue { id: format!("i-{i}"), identifier: format!("EXP-{i}"), title: format!("Issue {i}") }).collect();
    world.members = vec![DcNamed { id: "u-1".into(), name: "Ann".into() }];
    world.devices = vec![DcNamed { id: "dev-1".into(), name: "MacBook".into() }];
    world
}

/// One random change, as the world after it and the patch that says it.
fn mutate(rng: &mut Rng, world: &mut World, serial: usize) -> DcSessionIndexPatch {
    let mut patch = DcSessionIndexPatch::default();
    match rng.below(8) {
        // A message arrives: its session's digest and `updated_at`.
        0 | 1 => {
            let i = rng.below(world.sessions.len());
            let id = world.sessions[i].id.clone();
            world.sessions[i].updated_at = at(T0 + serial as i64 * 60_000);
            let digest = gen_digest(rng, &id, serial);
            world.digests.retain(|d| d.session_id != id);
            world.digests.push(digest.clone());
            patch.sessions = Some(DcChatSessionsPatch { rows: vec![world.sessions[i].clone()], ..Default::default() });
            patch.digests = Some(DcChatDigestsPatch { rows: vec![digest], ..Default::default() });
        }
        // A status change.
        2 | 3 => {
            let i = rng.below(world.sessions.len());
            let s = &mut world.sessions[i];
            s.busy = !s.busy;
            s.needs_input = rng.chance(30);
            s.status = rng.pick(&["idle", "running", "ended"]).into();
            patch.sessions = Some(DcChatSessionsPatch { rows: vec![s.clone()], ..Default::default() });
        }
        // A new tree.
        4 => {
            let s = gen_session(rng, format!("n-{serial}"), None);
            world.sessions.push(s.clone());
            patch.sessions = Some(DcChatSessionsPatch { rows: vec![s], ..Default::default() });
        }
        // A session goes (and its digest).
        5 => {
            let i = rng.below(world.sessions.len());
            let gone = world.sessions.remove(i);
            patch.sessions = Some(DcChatSessionsPatch { removed: vec![gone.id.clone()], ..Default::default() });
            if world.digests.iter().any(|d| d.session_id == gone.id) {
                world.digests.retain(|d| d.session_id != gone.id);
                patch.digests = Some(DcChatDigestsPatch { removed: vec![gone.id], ..Default::default() });
            }
        }
        // A read mark (or an archive).
        6 => {
            let roots: Vec<String> = world.sessions.iter().filter(|s| s.parent_id.is_none()).map(|s| s.id.clone()).collect();
            if let Some(id) = roots.get(rng.below(roots.len().max(1))) {
                world.reads.retain(|r| &r.session_id != id);
                let read = DcSessionRead { session_id: id.clone(), read_at: at(T0 + serial as i64 * 60_000), archived_at: rng.chance(30).then(|| at(T0)) };
                world.reads.push(read.clone());
                patch.reads = Some(DcSessionReadsPatch { rows: vec![read], ..Default::default() });
            }
        }
        // A pull request merges, a link and a viewer change.
        _ => {
            if let Some(pr) = world.prs.first_mut() {
                pr.state = "merged".into();
                patch.pull_requests = Some(DcChatPrsPatch { rows: vec![pr.clone()], ..Default::default() });
            }
            let session = world.sessions[rng.below(world.sessions.len())].id.clone();
            let link = DcSessionLink { session_id: session, issue_id: "i-1".into(), sort_order: 0.5 };
            if !world.links.iter().any(|l| l.session_id == link.session_id && l.issue_id == link.issue_id) {
                world.links.push(link.clone());
                patch.links = Some(DcSessionLinksPatch { rows: vec![link], ..Default::default() });
            }
            world.me = Some(format!("u-{}", rng.below(2)));
            patch.viewer = Some(DcViewer { id: world.me.clone() });
        }
    }
    patch
}

#[test]
fn a_patched_index_answers_as_the_rules_over_its_rows() {
    let mut rng = Rng(0x2547_6a);
    for round in 0..12 {
        let mut world = gen_world(&mut rng, 6 + round * 3);
        let mut caller = Caller::new();
        caller.apply(whole(&world));
        assert_same(&mut caller, &world, T0, &format!("round {round}, whole"));
        for step in 0..25 {
            let patch = mutate(&mut rng, &mut world, round * 100 + step);
            caller.apply(patch);
            let now = T0 + (step as i64) * 3_600_000;
            assert_same(&mut caller, &world, now, &format!("round {round}, step {step}"));
        }
    }
}

#[test]
fn a_tick_or_an_unchanged_row_crosses_nothing_again() {
    let mut rng = Rng(7);
    let world = gen_world(&mut rng, 30);
    let mut caller = Caller::new();
    caller.apply(whole(&world));
    caller.chats(DcChatListView::List, T0, 0);
    // The same minute again: every row is kept.
    let again = session_index_chats(caller.handle, DcChatsQuery { view: DcChatListView::List, now_ms: T0, utc_offset_minutes: 0, base: caller.generation }).unwrap();
    assert!(again.fresh.is_empty());
    assert!(again.keep.iter().all(|&i| i >= 0));
    // A stale base gets every row fresh.
    let stale = session_index_chats(caller.handle, DcChatsQuery { view: DcChatListView::List, now_ms: T0, utc_offset_minutes: 0, base: 12345 }).unwrap();
    assert_eq!(stale.fresh.len(), stale.keep.len());
}

#[test]
fn a_patch_that_does_not_fit_applies_nothing() {
    let caller = Caller::new();
    let patch = DcSessionIndexPatch { sessions: Some(DcChatSessionsPatch { removed: vec!["nope".into()], ..Default::default() }), ..Default::default() };
    assert!(matches!(session_index_apply(caller.handle, patch), Err(crate::DcError::Stale { .. })));
    assert!(matches!(session_index_chats(-5, DcChatsQuery::default()), Err(crate::DcError::Stale { .. })));
}

/// A local profile of the cold path (`cargo test --release -- --ignored cold_profile --nocapture`).
#[test]
#[ignore]
fn cold_profile() {
    let mut rng = Rng(11);
    let world = gen_world(&mut rng, 400);
    let digests: usize = world.digests.iter().map(|d| d.digest.as_ref().map_or(0, String::len)).sum();
    eprintln!("sessions {} digests {} bytes", world.sessions.len(), digests);
    for _ in 0..5 {
        let handle = session_index_new().unwrap();
        let t = std::time::Instant::now();
        let mut p = whole(&world);
        p.digests = None;
        session_index_apply(handle, p).unwrap();
        let a = t.elapsed();
        let t = std::time::Instant::now();
        session_index_apply(handle, DcSessionIndexPatch { digests: Some(DcChatDigestsPatch { reset: true, rows: world.digests.clone(), removed: vec![] }), ..Default::default() }).unwrap();
        let b = t.elapsed();
        let t = std::time::Instant::now();
        session_index_badges(handle, T0).unwrap();
        let c = t.elapsed();
        let t = std::time::Instant::now();
        let list = session_index_chats(handle, DcChatsQuery { view: DcChatListView::List, now_ms: T0, utc_offset_minutes: 0, base: 0 }).unwrap();
        let d = t.elapsed();
        eprintln!("sessions {a:?} digests {b:?} facts {c:?} rows+list {d:?} ({} rows)", list.fresh.len());
        session_index_drop(handle).unwrap();
    }
}
