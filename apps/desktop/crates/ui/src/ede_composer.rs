//! #EDE-361: THE New composer (new-composer.json) as eDE's shell draws it:
//! the page `new` of [`crate::ede_docs`]. The app's composer is a gpui view
//! ([`crate::chat_screen`] in [`crate::composer_dialog`]), not a genUI
//! document, so the holder builds the same composer from the catalogue
//! (Tabs `quiet`, the box with the title Input and the one text field, the
//! bottom row of subtle Selects, Menu for `···`) over the same rules and
//! writes: the tabs (`composer_tabs`), the team filter (`teamFilterPick`),
//! the issue's team > board pick (THE scope Select) and its property Selects
//! (`issue_draft`'s), an agent's read-only device and account and its model,
//! the `new:<userId>` draft with its state (composer-draft.json), Create =
//! `issues.create` and Send = ONE `sessions.send({agentId})`.
//!
//! The text is the shell's (`/draft/title`, `/draft/text`, typed in its
//! view): every edit reaches the holder as the page's input event; the
//! document carries `draft` with a `seeds.draft` seq the shell takes only
//! when it moves (a restore, a send, a discard), so an echo never writes
//! over what is being typed.
//!
//! Events: `open {tab?}` (the shell's entry: + = the default tab, New
//! issue = `issue`), `close` (the window went: the draft is written now),
//! `tab`, `teams`, `more`, `pick {slot}`, `text`, `ede-files {paths}`,
//! `unattach {key}`, `submit`, and the inputs `title` / `text`. A finished send asks the shell to `go` on: `close`, then
//! `chat:<root>` / `assistant` (the conversation it landed in) or
//! `issue:<identifier>` (the created issue).
//!
//! Files: the Composer's attach (the shell's chooser), a pasted or dropped
//! picture reach the holder as their paths (`ede-files`), read once off the
//! UI thread (no final symlink, no FIFO or device, no kernel filesystem,
//! capped) and staged as chips (a picture's is a thumbnail of the bytes, never
//! its path); Create uploads them as the issue's Files, a send into
//! the agent's team first. Not yet the shell's (the app's composer keeps
//! them): device tabs (a Temporary session's launcher), context chips.

use std::{cell::RefCell, collections::HashMap, rc::Rc};

use api::bus::DocEvent;
use domain::composer_draft::{self as draft_rules, ComposerDraftState, DraftAvailable, DraftIssue, DraftPicks};
use domain::new_composer::{
    composer_bottom_row, composer_has_content, composer_row, composer_tabs, team_filter_shown, ComposerFieldMode, ComposerFormFactor, ComposerPlace, ComposerTab,
    ComposerTabKind, ComposerTabs, ComposerTabsInput, ComposerTargetState, TeamFilter, NEW_COMPOSER,
};
use domain::IssuePriority;
use gpui::{App, AppContext as _, Context, Entity, Subscription};
use serde_json::{json, Value};
use sync::Store;

use crate::composer_context_row::{self as context_row, ContextSelect, ContextSlot};
use crate::new_composer::FilterTeam;

/// The page's key.
pub(crate) const PAGE: &str = "new";

/// The document's surface id.
const SURFACE_ID: &str = "ede-new-composer";

/// The bottom row's Selects' namespace.
const KEY: &str = "new-composer";

/// The issue's picks on its team (`issue_draft::IssueDraft`, headless).
#[derive(Clone, Debug)]
struct IssuePicks {
    team_id: String,
    status: crate::pickers::StatusPick,
    priority: IssuePriority,
    solo_member_id: Option<String>,
    has_agents: bool,
    assignee_id: Option<String>,
    assignee_agent_id: Option<String>,
    label_ids: Vec<String>,
}

impl IssuePicks {
    fn new(team_id: String, cx: &App) -> Self {
        let solo_member_id = crate::issue_draft::solo_member(&team_id, cx);
        Self {
            status: crate::issue_draft::default_status(&team_id, cx),
            priority: IssuePriority::None,
            has_agents: !crate::queries::team_agents(cx, &team_id).is_empty(),
            assignee_id: solo_member_id.clone(),
            assignee_agent_id: None,
            solo_member_id,
            label_ids: Vec::new(),
            team_id,
        }
    }

    /// `IssueDraft::apply_to_create`.
    fn apply_to_create(&self, input: &mut api::issues::IssuesCreateInput) {
        self.status.apply_to_create(input);
        input.priority = Some(self.priority);
        let assignee = api::issues::Assignee::of(self.assignee_id.as_deref(), self.assignee_agent_id.as_deref());
        input.assignee_id = assignee.user_id().map(str::to_string);
        input.assignee_agent_id = assignee.agent_id().map(str::to_string);
        if !self.label_ids.is_empty() {
            input.label_ids = Some(self.label_ids.clone());
        }
    }

    /// A restored issue half (`apply_issue_seed`).
    fn seed(&mut self, seed: &DraftIssue, cx: &App) {
        if let Some(status) = seed.status.as_deref() {
            let statuses = crate::queries::team_status_options(cx, &self.team_id);
            if let Some(found) = statuses.iter().find(|row| row.row_id.as_deref() == Some(status) || row.group_key == status) {
                self.status = crate::pickers::StatusPick::from_resolved(found);
            }
        }
        if let Some(priority) = seed.priority {
            self.priority = crate::chat_screen::new_host::priority_of(priority);
        }
        if seed.assignee_id.is_some() {
            self.assignee_id = seed.assignee_id.clone();
            self.assignee_agent_id = None;
        }
        if !seed.label_ids.is_empty() {
            self.label_ids = seed.label_ids.clone();
        }
    }

    /// status · priority · assignee · labels as `(slot, Select props)`
    /// (`IssueDraft::property_selects`).
    fn selects(&self, cx: &App) -> Vec<(&'static str, Value)> {
        let mut out = Vec::new();
        let statuses = crate::queries::team_status_options(cx, &self.team_id);
        let current = self.status.clone();
        let resolved = statuses
            .iter()
            .find(|status| status.row_id.is_some() && status.row_id == current.status_id || (current.status_id.is_none() && status.anchor() == current.anchor))
            .cloned()
            .unwrap_or_else(|| domain::statuses::constructed_default(current.anchor));
        let offered = self.offered_statuses(cx);
        out.push(("status", domain::issue_property_select::status_select_props(&crate::property_select::status_rows(&offered), Some(&resolved.group_key), false, None)));
        out.push(("priority", domain::issue_property_select::priority_select_props(self.priority.as_wire(), None)));
        if self.solo_member_id.is_none() || self.has_agents || self.assignee_agent_id.is_some() {
            let users = crate::queries::team_users(cx, &self.team_id);
            let agents = crate::queries::team_agents(cx, &self.team_id);
            out.push(("assignee", crate::issue_draft::assignee_props(&users, &agents, self.assignee_id.as_deref(), self.assignee_agent_id.as_deref())));
        }
        let labels = crate::queries::team_labels(cx, &self.team_id);
        out.push(("labels", crate::issue_draft::labels_props(&labels, &self.label_ids)));
        out
    }

    fn offered_statuses(&self, cx: &App) -> Vec<domain::statuses::ResolvedStatus> {
        let statuses = crate::queries::team_status_options(cx, &self.team_id);
        crate::pickers::status_menu_options(&statuses, crate::pickers::StatusMenuScope::Assignable).into_iter().cloned().collect()
    }

    /// A property Select's pick.
    fn pick(&mut self, slot: &str, value: &str, cx: &App) {
        match slot {
            "status" => {
                if let Some(status) = self.offered_statuses(cx).iter().find(|status| status.group_key == value) {
                    self.status = crate::pickers::StatusPick::from_resolved(status);
                }
            }
            "priority" => {
                let priority = IssuePriority::from_wire(value);
                if priority != IssuePriority::Unknown {
                    self.priority = priority;
                }
            }
            "assignee" => {
                let value = (value != crate::issue_draft::UNASSIGNED_OPTION).then_some(value);
                let assignee = crate::picker::assignee_picker::assignee_from_value(value);
                self.assignee_id = assignee.user_id().map(str::to_string);
                self.assignee_agent_id = assignee.agent_id().map(str::to_string);
            }
            "labels" => {
                let known: Vec<String> = crate::queries::team_labels(cx, &self.team_id).into_iter().map(|label| label.id).collect();
                self.label_ids = value.split(',').filter(|id| known.iter().any(|known| known == id)).map(str::to_string).collect();
            }
            _ => {}
        }
    }
}

/// How many pictures and other files one send carries, together: THE
/// contract cap the app's composer shares (#EXP-2900).
const MAX_FILES: usize = domain::composer_attachments::COMPOSER_MAX_ATTACHMENTS;

/// A picked, pasted or dropped file, read when it came. The document never
/// carries its path (every bus reader sees the document): a picture's tile
/// is a small thumbnail of the staged bytes.
#[derive(Clone, Debug)]
struct Staged {
    key: u64,
    name: String,
    mime: String,
    bytes: std::sync::Arc<Vec<u8>>,
    /// The team it is uploaded into and its id there, once it is.
    uploaded: Option<(String, String)>,
    /// A picture's tile: a `data:` PNG of at most [`THUMB_PX`] square.
    thumb: Option<String>,
}

impl Staged {
    /// Its removable Chip (the app's file tile: the picture, else the file's glyph).
    fn chip(&self) -> Value {
        let lead = match &self.thumb {
            Some(src) => json!({"id": format!("nc_file_{}_lead", self.key), "component": "Image", "props": {"src": src, "alt": self.name, "fit": "cover", "width": 20, "height": 20, "loading": "eager", "fallback": "image"}, "style": {"borderRadius": 4}}),
            None => json!({"id": format!("nc_file_{}_lead", self.key), "component": "Icon", "props": {"name": "ui-attach", "size": "sm"}}),
        };
        json!({
            "id": format!("nc_file_{}", self.key), "component": "Chip",
            "props": {"label": self.name, "shape": "rect", "removable": true},
            "slots": {"leading": lead},
            "on": {"remove": {"event": {"name": "unattach", "context": {"key": self.key}}}},
        })
    }
}

/// The staged bytes as an upload reads them, never copied.
struct FileBytes(std::sync::Arc<Vec<u8>>);

impl AsRef<[u8]> for FileBytes {
    fn as_ref(&self) -> &[u8] {
        &self.0
    }
}

/// A file read off the UI thread, before it is staged.
#[derive(Debug)]
struct Loaded {
    name: String,
    mime: String,
    bytes: Vec<u8>,
    thumb: Option<String>,
}

/// A picture tile's thumbnail edge (the chip's 20 px at 2x).
const THUMB_PX: u32 = 40;

/// A file's type by its name (what the uploads declare).
fn mime_of(name: &str) -> &'static str {
    match name.rsplit('.').next().map(str::to_ascii_lowercase).as_deref() {
        Some("png") => "image/png",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("gif") => "image/gif",
        Some("webp") => "image/webp",
        Some("pdf") => "application/pdf",
        Some("txt" | "md" | "log") => "text/plain",
        Some("json") => "application/json",
        Some("zip") => "application/zip",
        _ => "application/octet-stream",
    }
}

/// Why a named file is not read.
#[derive(Debug, PartialEq, Eq)]
enum Refused {
    /// Not a regular file (a symlink, a FIFO, a device, a directory) or gone.
    NotAFile,
    /// On a kernel filesystem (procfs, sysfs and the like).
    Kernel,
    /// Over its cap (as stat'ed, or grown past it while read).
    TooBig,
}

/// The kernel's pseudo filesystems (`statfs(2)` `f_type`): their files are
/// the system's or a process's own state, never a person's document, and
/// report a size of 0. devtmpfs holds only device nodes (not regular files).
const KERNEL_FS: [i64; 11] = [
    0x9fa0,     // proc
    0x6265_6572, // sysfs
    0x6462_6720, // debugfs
    0x7472_6163, // tracefs
    0x7363_6673, // securityfs
    0x6367_7270, // cgroup2
    0x0027_e0eb, // cgroup
    0xcafe_4a11, // bpf
    0x6265_6570, // configfs
    0xde5e_81e4, // efivarfs
    0x6e73_6673, // nsfs
];

/// Reads one file the shell named, at most `cap` bytes: opened without
/// following a final symlink and without blocking (a FIFO), the OPENED file
/// checked (`fstat`: a regular file within the cap; `fstatfs`: not a kernel
/// filesystem), then read with a hard bound (a file that grows past the cap
/// while read is refused). Off the UI thread.
fn read_capped(path: &std::path::Path, cap: usize) -> Result<Vec<u8>, Refused> {
    use std::{io::Read, os::unix::fs::OpenOptionsExt as _, os::fd::AsRawFd as _};
    let file = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC)
        .open(path)
        .map_err(|_| Refused::NotAFile)?;
    let meta = file.metadata().map_err(|_| Refused::NotAFile)?;
    if !meta.file_type().is_file() {
        return Err(Refused::NotAFile);
    }
    // SAFETY: `fs` is a plain C struct the call fills; the fd is `file`'s, open for the call.
    let mut fs: libc::statfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::fstatfs(file.as_raw_fd(), &mut fs) } != 0 || KERNEL_FS.contains(&(fs.f_type as i64)) {
        return Err(Refused::Kernel);
    }
    if meta.len() > cap as u64 {
        return Err(Refused::TooBig);
    }
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    file.take(cap as u64 + 1).read_to_end(&mut bytes).map_err(|_| Refused::NotAFile)?;
    if bytes.len() > cap {
        return Err(Refused::TooBig);
    }
    Ok(bytes)
}

/// The picture formats a tile is decoded from, by the mime its name gives.
fn tile_format(mime: &str) -> Option<image::ImageFormat> {
    match mime {
        "image/png" => Some(image::ImageFormat::Png),
        "image/jpeg" => Some(image::ImageFormat::Jpeg),
        "image/gif" => Some(image::ImageFormat::Gif),
        "image/webp" => Some(image::ImageFormat::WebP),
        _ => None,
    }
}

/// A picture's tile: a PNG `data:` URL of at most [`THUMB_PX`] square (a
/// few KB, whatever the picture's size). Decoded only when the bytes are the
/// format the name says and that is PNG, JPEG, GIF or WebP (no other decoder
/// the `image` build carries runs on a person's file), within the bounds a
/// tile needs; anything else has no tile (the file still attaches).
fn thumbnail(bytes: &[u8], mime: &str) -> Option<String> {
    use base64::Engine as _;
    let want = tile_format(mime)?;
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().ok()?;
    if reader.format() != Some(want) {
        return None;
    }
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(8_192);
    limits.max_image_height = Some(8_192);
    limits.max_alloc = Some(128 * 1024 * 1024);
    reader.limits(limits);
    let small = reader.decode().ok()?.thumbnail(THUMB_PX, THUMB_PX);
    let mut png = Vec::new();
    small.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).ok()?;
    Some(format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(png)))
}

/// The files the shell handed over, read in order off the UI thread, at most
/// `room` of them: regular files only, pictures up to 10 MB, other files up
/// to 50 MB. The refused are named (the toast), never their paths.
fn load(paths: &[String], room: usize) -> (Vec<Loaded>, Vec<String>) {
    let (mut loaded, mut refused) = (Vec::new(), Vec::new());
    for path in paths {
        let p = std::path::Path::new(path);
        let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("file").to_string();
        let mime = mime_of(&name).to_string();
        let image = mime.starts_with("image/");
        let cap = if image { api::attachment_upload::MAX_IMAGE_UPLOAD_BYTES } else { api::attachment_upload::MAX_FILE_UPLOAD_BYTES };
        if loaded.len() >= room {
            refused.push(name);
            continue;
        }
        match read_capped(p, cap) {
            Ok(bytes) => {
                let thumb = if image { thumbnail(&bytes, &mime) } else { None };
                loaded.push(Loaded { name, mime, bytes, thumb });
            }
            Err(_) => refused.push(name),
        }
    }
    (loaded, refused)
}

/// Stages what [`load`] read, up to [`MAX_FILES`] in all (two drops at
/// once): the rest is refused by name.
fn admit(loaded: Vec<Loaded>, staged: &mut Vec<Staged>, next: &mut u64, refused: &mut Vec<String>) {
    for file in loaded {
        if staged.len() >= MAX_FILES {
            refused.push(file.name);
            continue;
        }
        *next += 1;
        staged.push(Staged { key: *next, name: file.name, mime: file.mime, bytes: std::sync::Arc::new(file.bytes), uploaded: None, thumb: file.thumb });
    }
}

/// The composer, headless.
#[derive(Default)]
struct Composer {
    tab_pick: Option<String>,
    /// #EXP-2974: the picked tab's last known name, for when it is gone.
    tab_name: Option<String>,
    team_filter: TeamFilter,
    title: String,
    text: String,
    board: Option<String>,
    issue: Option<IssuePicks>,
    pending_issue_seed: Option<DraftIssue>,
    agent_models: HashMap<String, String>,
    draft: crate::composer_drafts::DraftField,
    restored: bool,
    /// A create or send in flight.
    busy: bool,
    /// Moves when the shell must take `draft` (a restore, a send, a discard).
    seed: u64,
    /// The viewer (the signed-in account's user; the demo's own).
    viewer: Option<String>,
    /// The files that go with the send (never kept in the draft).
    files: Vec<Staged>,
    next_file: u64,
}

impl Composer {
    fn me(&self, cx: &App) -> Option<String> {
        self.viewer.clone().or_else(|| crate::queries::active_account(cx).map(|account| account.user_id))
    }

    /// The viewer's agents across every member team (`tab_agents`).
    fn agents(&self, cx: &App) -> Vec<domain::rows::AgentDefRow> {
        crate::session_data::member_agent_defs_of(self.me(cx), cx)
    }

    fn tabs(&self, cx: &App) -> ComposerTabs {
        let agents = self.agents(cx);
        let agents_loaded = Store::try_global(cx).is_some_and(|store| {
            let collections = store.collections();
            collections.teams.read(cx).is_caught_up() && collections.agents.read(cx).is_caught_up()
        });
        // A device is the app's: one restored here is not available.
        composer_tabs(
            &agents,
            ComposerTabsInput {
                me: self.me(cx).as_deref(),
                devices: &[],
                picked: self.tab_pick.as_deref(),
                picked_name: self.tab_name.as_deref(),
                agents_loaded,
                devices_loaded: true,
            },
        )
    }

    /// A pick, and its name once its target is there (kept for when it goes).
    fn pick_tab(&mut self, tab: String, cx: &App) {
        self.tab_pick = Some(tab);
        self.tab_name = None;
        self.note_tab(cx);
    }

    /// The pick's name; with something written the shown default IS the pick.
    fn note_tab(&mut self, cx: &App) {
        let tabs = self.tabs(cx);
        if tabs.state != ComposerTargetState::Ready {
            return;
        }
        if self.tab_pick.is_none() && self.restored && self.has_content() {
            self.tab_pick = Some(tabs.selected.clone());
        }
        if self.tab_pick.is_some() {
            self.tab_name = tabs.selected_tab().map(|tab| tab.label.clone());
        }
    }

    fn selected(&self, cx: &App) -> Option<ComposerTab> {
        self.tabs(cx).selected_tab().cloned()
    }

    fn selected_agent(&self, cx: &App) -> Option<domain::rows::AgentDefRow> {
        let tab = self.selected(cx).filter(|tab| tab.kind == ComposerTabKind::Agent)?;
        let id = tab.target_id()?;
        self.agents(cx).into_iter().find(|agent| agent.id == id)
    }

    fn filter_teams(cx: &App) -> Vec<FilterTeam> {
        let Some(store) = Store::try_global(cx) else { return Vec::new() };
        store.collections().teams_sorted(cx).into_iter().map(|team| FilterTeam { id: team.id, name: team.name }).collect()
    }

    fn team_in_filter(&self, team_id: &str, cx: &App) -> bool {
        let member = Store::try_global(cx).is_some_and(|store| store.collections().teams.read(cx).get(team_id).is_some());
        member
            && match &self.team_filter {
                TeamFilter::All => true,
                TeamFilter::Teams(ids) => ids.iter().any(|id| id == team_id),
            }
    }

    /// The Issue tab's board (`issue_board_id`): the pick, else the
    /// remembered issue scope, else the first board of the filtered teams.
    fn board_id(&mut self, cx: &mut App) -> Option<String> {
        let store = Store::try_global(cx)?;
        let collections = store.collections().clone();
        let usable = |this: &Self, id: &str, cx: &App| collections.boards.read(cx).get(id).is_some_and(|board| this.team_in_filter(&board.team_id, cx));
        if self.board.as_deref().is_some_and(|id| usable(self, id, cx)) {
            return self.board.clone();
        }
        let remembered = crate::scope_pill::resolve(crate::scope_pill::Surface::Issue, &crate::scope_pill::Open::default(), cx).board_id;
        let found = remembered.filter(|id| usable(self, id, cx)).or_else(|| {
            collections
                .teams_sorted(cx)
                .into_iter()
                .filter(|team| self.team_in_filter(&team.id, cx))
                .find_map(|team| collections.boards_in_team(&team.id, cx).into_iter().find(|board| board.team_id == team.id))
                .map(|board| board.id)
        });
        if found.is_some() || self.board.as_deref().is_some_and(str::is_empty) {
            self.board = found;
        }
        self.board.clone().filter(|id| usable(self, id, cx))
    }

    fn board_team(&self, cx: &App) -> Option<String> {
        let board = self.board.as_deref()?;
        Store::try_global(cx)?.collections().boards.read(cx).get(board).map(|board| board.team_id.clone())
    }

    /// The property picks on the board's team (`ensure_issue_draft`).
    fn ensure_issue(&mut self, cx: &mut App) {
        if self.board_id(cx).is_none() {
            return;
        }
        let Some(team) = self.board_team(cx) else { return };
        match &self.issue {
            Some(issue) if issue.team_id == team => {}
            Some(_) => {
                // #EXP-2125: another team's board: the team's picks go, the priority stays.
                let priority = self.issue.as_ref().map(|issue| issue.priority).unwrap_or(IssuePriority::None);
                let mut picks = IssuePicks::new(team, cx);
                picks.priority = priority;
                self.issue = Some(picks);
            }
            None => {
                let mut picks = IssuePicks::new(team, cx);
                if let Some(seed) = self.pending_issue_seed.take() {
                    picks.seed(&seed, cx);
                }
                self.issue = Some(picks);
            }
        }
    }

    /// composer-draft.json `state` (`draft_state`).
    fn draft_state(&self, cx: &App) -> ComposerDraftState {
        let has_issue = !self.title.is_empty() || self.board.is_some();
        let issue = self.issue.as_ref();
        ComposerDraftState {
            tab: self.tab_pick.clone(),
            tab_name: self.tab_name.clone(),
            teams: self.team_filter.clone(),
            issue: has_issue.then(|| DraftIssue {
                title: self.title.clone(),
                team_id: self.board_team(cx),
                board_id: self.board.clone(),
                status: issue.and_then(|issue| issue.status.status_id.clone()),
                priority: issue.and_then(|issue| crate::chat_screen::new_host::priority_number(issue.priority)),
                assignee_id: issue.and_then(|issue| issue.assignee_id.clone()),
                label_ids: issue.map(|issue| issue.label_ids.clone()).unwrap_or_default(),
            }),
            picks: DraftPicks {
                model: self.selected(cx).filter(|tab| tab.kind == ComposerTabKind::Agent).and_then(|tab| tab.target_id().and_then(|id| self.agent_models.get(id).cloned())),
                ..Default::default()
            },
            attachment_ids: Vec::new(),
            expanded: false,
        }
    }

    fn save_state(&mut self, cx: &mut App) {
        if !self.restored {
            return;
        }
        let state = self.draft_state(cx);
        let text = self.text.clone();
        self.draft.set_state(&text, state, cx);
    }

    fn has_content(&self) -> bool {
        composer_has_content(&self.text, Some(&self.title), &[]) || !self.files.is_empty()
    }

    /// The `new:` row back (`restore_draft`): its text, its state clamped
    /// to what the viewer has now. Waits for the shapes and the drafts.
    fn restore(&mut self, cx: &mut App) -> bool {
        if self.restored || !crate::navigation::shapes_ready(cx) || !crate::composer_drafts::ready(cx) {
            return false;
        }
        let Some(target) = crate::new_composer::draft_target(cx) else { return false };
        let team = Self::filter_teams(cx).first().map(|team| team.id.clone());
        self.draft = crate::composer_drafts::DraftField::new(Some(target), team);
        self.restored = true;
        let Some(key) = self.draft.key().map(str::to_string) else { return true };
        if self.text.is_empty() {
            self.text = crate::composer_drafts::shown(&key, cx);
        }
        let raw = crate::composer_drafts::local_state(&key, cx).map(|state| state.to_json()).or_else(|| crate::composer_drafts::synced_state(&key, cx));
        if let Some(raw) = raw {
            let available = DraftAvailable {
                team_ids: Self::filter_teams(cx).into_iter().map(|team| team.id).collect(),
                device_ids: Vec::new(),
                repository_ids: Vec::new(),
            };
            let state = draft_rules::restore_state(&raw, &available);
            if self.tab_pick.is_none() {
                self.tab_pick = state.tab.clone();
                self.tab_name = state.tab_name.clone();
            }
            self.team_filter = state.teams.clone();
            if let Some(issue) = state.issue.clone() {
                if self.title.is_empty() {
                    self.title = issue.title.clone();
                }
                if self.board.is_none() {
                    self.board = issue.board_id.clone();
                }
                self.pending_issue_seed = Some(issue);
            }
            if let (Some(agent), Some(model)) = (state.tab.as_deref().and_then(|tab| tab.strip_prefix("agent:")), state.picks.model.clone()) {
                self.agent_models.insert(agent.to_string(), model);
            }
        }
        self.seed += 1;
        self.ensure_issue(cx);
        true
    }

    /// Drop the draft (a send, Create, Discard draft): text, title, state.
    fn discard(&mut self, cx: &mut App) {
        self.title.clear();
        self.text.clear();
        self.files.clear();
        self.issue = None;
        self.pending_issue_seed = None;
        self.draft.discard(cx);
        self.seed += 1;
    }
}

/// The page on the holder bus.
pub(crate) struct ComposerPage {
    state: Rc<RefCell<Composer>>,
    changed: crate::ede_docs::Changed,
    go: crate::ede_docs::Go,
    _watch: Option<Entity<Watch>>,
}

/// Rebuilds the page on every synced change (teams, boards, statuses, the
/// draft row arriving).
struct Watch {
    _subscriptions: Vec<Subscription>,
}

/// `ede_docs::open`'s arm for `new`.
pub(crate) fn open(key: &str, go: crate::ede_docs::Go, changed: crate::ede_docs::Changed, cx: &mut App) -> Option<Box<dyn crate::ede_docs::DocPage>> {
    if key != PAGE {
        return None;
    }
    let state: Rc<RefCell<Composer>> = Rc::default();
    let store = Store::try_global(cx).map(|store| (store.collections().clone(), store.state()));
    let watch = store.map(|(collections, sync_state)| {
        let state = state.clone();
        let changed = changed.clone();
        cx.new(move |cx: &mut Context<Watch>| {
            let on_change = move |_: &mut Watch, cx: &mut Context<Watch>| {
                {
                    let mut composer = state.borrow_mut();
                    composer.restore(cx);
                    composer.note_tab(cx);
                    composer.ensure_issue(cx);
                }
                changed(cx);
            };
            let mut subscriptions = collections.observe_all_with(cx, on_change.clone());
            subscriptions.push(cx.observe(&sync_state, move |this: &mut Watch, _, cx| on_change(this, cx)));
            Watch { _subscriptions: subscriptions }
        })
    });
    state.borrow_mut().restore(cx);
    Some(Box::new(ComposerPage { state, changed, go, _watch: watch }))
}

/// #EXP-2974: a place of the grouped top row: Issue is a button, the agent and
/// device pickers THE Select, subtle, naming the recipient or their default.
fn place_node(place: &ComposerPlace, tabs: &[ComposerTab], icon: &dyn Fn(&ComposerTab) -> String, color: &dyn Fn(&ComposerTab) -> Option<String>) -> Value {
    if place.menu.is_none() {
        return json!({
            "id": "nc_place_issue", "component": "Button",
            "props": {"label": place.label, "icon": "nav-create-issue", "variant": if place.selected { "secondary" } else { "ghost" }, "size": "sm"},
            "style": {"flexShrink": 0},
            "on": {"press": {"event": {"name": "tab", "context": {"value": place.value}}}},
        });
    }
    let mut props = crate::new_composer::place_props(place, tabs, icon, color);
    props["triggerVariant"] = json!("subtle");
    props["placeholder"] = json!(place.label);
    let id = props["name"].clone();
    json!({"id": id, "component": "Select", "props": props, "style": {"minWidth": 0}, "on": {"change": {"event": {"name": "tab"}}}})
}

/// A Select node of the bottom row.
fn select_node(slot: &str, mut props: Value) -> Value {
    props["triggerVariant"] = json!("subtle");
    props["name"] = json!(format!("{KEY}-{slot}"));
    json!({"id": format!("nc_{slot}"), "component": "Select", "props": props, "on": {"change": {"event": {"name": "pick", "context": {"slot": slot}}}}})
}

impl ComposerPage {
    /// The document's tree for the composer now (the catalogue's parts).
    fn root(&self, composer: &mut Composer, cx: &mut App) -> Value {
        let copy = &NEW_COMPOSER.copy;
        let ids = &NEW_COMPOSER.test_ids;
        let tabs = composer.tabs(cx);
        let agents = composer.agents(cx);
        let tab = tabs.selected_tab().cloned();
        let kind = tab.as_ref().map_or(ComposerTabKind::Issue, |tab| tab.kind);
        let icon = |tab: &ComposerTab| crate::new_composer::tab_icon(tab, &agents, cx);
        let color = |tab: &ComposerTab| crate::new_composer::tab_icon_color(tab, &agents);
        // #EXP-2974 (`composerRow`): the holder cannot measure the shell's
        // row, so only the fixture's `maxVisible` groups it.
        let row = composer_row(&tabs, ComposerFormFactor::Wide, true);
        let mut top = if row.grouped {
            row.places.iter().map(|place| place_node(place, &tabs.tabs, &icon, &color)).collect()
        } else {
            let mut tabs_node = crate::new_composer::tabs_tree(&tabs.tabs, &icon, &color);
            tabs_node["on"] = json!({"change": {"event": {"name": "tab"}}});
            tabs_node["props"]["value"] = json!(tabs.selected);
            vec![tabs_node]
        };
        // `···`: Discard draft.
        if composer.has_content() {
            let more = json!([{"label": copy.discard, "value": crate::new_composer::DISCARD, "icon": "ui-close"}]);
            top.push(json!({
                "id": ids.more, "component": "Menu", "props": {"items": more, "align": "start"},
                "children": [{"id": "nc_more_button", "component": "Button", "props": {"icon": "ui-more", "variant": "ghost", "size": "icon"}}],
                "on": {"select": {"event": {"name": "more"}}},
            }));
        }
        top.push(json!({"id": "nc_top_space", "component": "Box", "style": {"flexGrow": 1}}));
        let teams = Composer::filter_teams(cx);
        if team_filter_shown(kind, teams.len()) {
            let mut props = crate::new_composer::team_filter_props(&composer.team_filter, &teams);
            props["name"] = json!(ids.team_filter);
            top.push(json!({"id": "nc_teams", "component": "Select", "props": props, "style": {"flexShrink": 0}, "on": {"change": {"event": {"name": "teams"}}}}));
        }
        // THE BOX: the title (the Issue tab), the one text field, the files.
        let issue_tab = kind == ComposerTabKind::Issue;
        let placeholder = match kind {
            ComposerTabKind::Issue => copy.description_placeholder.clone(),
            ComposerTabKind::Agent => copy.agent_placeholder.replace("{name}", tab.as_ref().map_or("", |tab| tab.label.as_str())),
            ComposerTabKind::Device => copy.device_placeholder.clone(),
        };
        // The title and the staged files sit in the Composer's card, above
        // the text; the Composer's own control is `+` files (its attach,
        // paste and drop) and the send.
        let mut above = Vec::new();
        if issue_tab {
            above.push(json!({
                "id": ids.title, "component": "Input",
                "props": {"label": copy.title_placeholder, "name": "title", "variant": "bare", "placeholder": copy.title_placeholder, "value": {"@path": "/draft/title"}},
                "style": {"fontSize": 16, "fontWeight": 600},
            }));
        }
        if !composer.files.is_empty() {
            let chips: Vec<Value> = composer.files.iter().map(Staged::chip).collect();
            above.push(json!({"id": "nc_files", "component": "Box", "style": {"display": "flex", "flexDirection": "row", "flexWrap": "wrap", "gap": 8}, "children": chips}));
        }
        let mut field = json!({
            "id": ids.field, "component": "Composer",
            "props": {"placeholder": placeholder, "value": {"@path": "/draft/text"}, "attachments": true},
            "on": {
                "submit": {"event": {"name": "submit"}},
                "change": {"event": {"name": "text", "context": {"text": {"@path": "/draft/text"}}}},
                "attach": {"event": {"name": "attach"}},
            },
        });
        // The Issue tab's send is Create issue (its name; the catalogue's
        // Composer draws the one round send).
        if issue_tab {
            field["props"]["submitLabel"] = json!(copy.create_issue);
        }
        if !above.is_empty() {
            field["slots"] = json!({"above": {"id": "nc_above", "component": "Box", "style": {"display": "flex", "flexDirection": "column", "gap": 8, "paddingLeft": 10, "paddingRight": 10}, "children": above}});
        }
        // THE BOTTOM ROW: the selected tab's Selects.
        let mut bottom = Vec::new();
        match kind {
            ComposerTabKind::Issue => {
                composer.ensure_issue(cx);
                let board = composer.board_id(cx);
                if let Some(board) = board.as_deref().and_then(|id| Store::try_global(cx).and_then(|store| store.collections().boards.read(cx).get(id).cloned())) {
                    let only = match &composer.team_filter {
                        TeamFilter::Teams(ids) if ids.len() == 1 => ids.first().cloned(),
                        _ => None,
                    };
                    let pill = crate::scope_pill::ScopePill {
                        id: KEY.into(),
                        surface: crate::scope_pill::Surface::Issue,
                        value: domain::scope_picker::ScopeValue { team_id: Some(board.team_id.clone()), board_id: Some(board.id.clone()), team_ids: None },
                        resolved: None,
                        only,
                        disabled: composer.busy,
                        flash: 0,
                        host: None,
                        subtle: true,
                        on_pick: Rc::new(|_, _, _| {}),
                    };
                    bottom.push(select_node("board", pill.select_props(cx)));
                }
                if let Some(issue) = composer.issue.as_ref() {
                    bottom.extend(issue.selects(cx).into_iter().map(|(slot, props)| select_node(slot, props)));
                }
            }
            ComposerTabKind::Agent => {
                if let Some(agent) = composer.selected_agent(cx) {
                    let row = composer_bottom_row(kind, agent.model.is_some());
                    let (device, device_icon, login) = context_row::agent_runner(&agent, cx);
                    let copy = &domain::composer_context_row::COMPOSER_CONTEXT_ROW.copy;
                    for field in &row.fields {
                        let select = match field.id.as_str() {
                            "device" => Some(ContextSelect::read(KEY, ContextSlot::Device, device.clone(), device_icon.clone(), copy.no_device.clone())),
                            "account" => {
                                let mark = agent.cli.as_deref().and_then(coding::CodingAgent::parse).map(|cli| context_row::agent_mark(cli).to_string());
                                Some(ContextSelect::read(KEY, ContextSlot::Account, login.clone(), mark, context_row::login_placeholder(agent.cli.as_deref())))
                            }
                            "model" => Some(agent_model(composer, &agent, field.mode, cx)),
                            _ => None,
                        };
                        if let Some(select) = select {
                            bottom.push(select_node(field.id.as_str(), select.props()));
                        }
                    }
                }
            }
            ComposerTabKind::Device => {}
        }
        let mut children = vec![
            json!({"id": "nc_top", "component": "Box", "style": {"display": "flex", "flexDirection": "row", "alignItems": "center", "gap": 4}, "children": top}),
            field,
            json!({"id": ids.bottom_row, "component": "Box", "style": {"display": "flex", "flexDirection": "row", "alignItems": "center", "gap": 4, "paddingLeft": 4}, "children": bottom}),
        ];
        // The picked target is gone: its line under the box.
        if let Some(notice) = &tabs.notice {
            children.push(json!({"id": "nc_notice", "component": "Text", "props": {"text": notice, "variant": "muted"}, "style": {"color": "$color.warning", "paddingLeft": 4}}));
        }
        json!({
            "id": ids.root, "component": "Box",
            "style": {"display": "flex", "flexDirection": "column", "gap": 8, "padding": 16, "width": "100%"},
            "children": children,
        })
    }
}

/// An agent tab's model (`agent_model_select`): the definition's pin
/// (read-only), else this composer's pick, else the conversation's, else
/// the CLI default; every model listed explicitly.
fn agent_model(composer: &Composer, agent: &domain::rows::AgentDefRow, mode: ComposerFieldMode, cx: &App) -> ContextSelect {
    use coding::CodingAgentExt as _;
    let cli = agent.cli.as_deref().and_then(coding::CodingAgent::parse).unwrap_or(coding::CodingAgent::Claude);
    let conversation = crate::session_data::my_conversation(&agent.id, cx).and_then(|row| row.model).filter(|model| !model.is_empty());
    let current = agent.model.clone().or_else(|| composer.agent_models.get(&agent.id).cloned()).or(conversation).unwrap_or_else(|| cli.default_model().to_string());
    let options = crate::chat_screen::new_host::model_options(crate::coding_selects::model_choices_for(cli), &current);
    if mode == ComposerFieldMode::Read {
        let label = options.iter().find(|option| option.value == current).map(|option| option.label.clone());
        return ContextSelect::read(KEY, ContextSlot::Model, label, None, crate::chat_screen::MENU_MODEL.to_string());
    }
    ContextSelect {
        key: KEY.into(),
        slot: ContextSlot::Model,
        accounts: None,
        options,
        value: Some(current),
        placeholder: crate::chat_screen::MENU_MODEL.to_string(),
        disabled: composer.busy,
        on_pick: Some(Rc::new(|_, _, _| {})),
    }
}

/// A pick's value: a Select's `{value}` payload (or its context's).
pub(crate) fn picked(payload: &Option<Value>, context: &Value) -> Option<String> {
    let value = payload.as_ref().and_then(|p| p.get("value")).or_else(|| context.get("value"))?;
    Some(match value {
        Value::String(s) => s.clone(),
        Value::Array(items) => items.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(","),
        other => other.to_string(),
    })
}

impl crate::ede_docs::DocPage for ComposerPage {
    fn doc(&self, cx: &mut App) -> Value {
        if crate::queries::active_account(cx).is_none() {
            return Value::Null;
        }
        self.document(cx)
    }

    fn event(&self, event: DocEvent, cx: &mut App) -> Result<(), String> {
        self.take(event, cx)
    }
}

impl ComposerPage {
    /// The document now (`{surfaceId, root, data, seeds, hasContent, busy}`).
    fn document(&self, cx: &mut App) -> Value {
        let mut composer = self.state.borrow_mut();
        let root = self.root(&mut composer, cx);
        json!({
            "surfaceId": SURFACE_ID,
            "root": root,
            "data": {"draft": {"title": composer.title, "text": composer.text}},
            "seeds": {"draft": composer.seed},
            "hasContent": composer.has_content(),
            "busy": composer.busy,
        })
    }

    fn take(&self, event: DocEvent, cx: &mut App) -> Result<(), String> {
        match event {
            DocEvent::Input { name, value, .. } => {
                let text = value.as_str().unwrap_or_default().to_string();
                let mut composer = self.state.borrow_mut();
                match name.as_str() {
                    "title" => {
                        composer.title = text;
                        composer.note_tab(cx);
                        composer.save_state(cx);
                    }
                    name if name == "text" || name == NEW_COMPOSER.test_ids.field => {
                        composer.text = text.clone();
                        composer.note_tab(cx);
                        let state = composer.draft_state(cx);
                        if composer.restored {
                            composer.draft.set_state(&text, state, cx);
                            composer.draft.edited(&text, cx);
                        }
                    }
                    // A Select reports its pick as an input too: its action takes it.
                    _ => {}
                }
                Ok(())
            }
            DocEvent::Action { name, context, payload, .. } => self.act(&name, &context, &payload, cx),
        }
    }
}

impl ComposerPage {
    fn act(&self, name: &str, context: &Value, payload: &Option<Value>, cx: &mut App) -> Result<(), String> {
        match name {
            "open" => {
                let tab = payload.as_ref().and_then(|p| p["tab"].as_str()).or_else(|| context["tab"].as_str()).map(str::to_string);
                let mut composer = self.state.borrow_mut();
                composer.restore(cx);
                if let Some(tab) = tab {
                    composer.pick_tab(tab, cx);
                    composer.save_state(cx);
                }
                // The shell's fresh view takes the text as it is.
                composer.seed += 1;
                composer.ensure_issue(cx);
                Ok(())
            }
            "close" => {
                self.state.borrow().draft.leave(cx);
                Ok(())
            }
            "tab" => {
                let value = picked(payload, context).ok_or("no tab")?;
                let mut composer = self.state.borrow_mut();
                // A picker's close reports no value.
                if value.is_empty() {
                    return Ok(());
                }
                composer.pick_tab(value, cx);
                composer.ensure_issue(cx);
                composer.save_state(cx);
                Ok(())
            }
            "more" => {
                let value = picked(payload, context).ok_or("no pick")?;
                let mut composer = self.state.borrow_mut();
                if value == crate::new_composer::DISCARD {
                    composer.discard(cx);
                }
                Ok(())
            }
            "teams" => {
                let raw = picked(payload, context).unwrap_or_default();
                let ids: Vec<String> = Composer::filter_teams(cx).into_iter().map(|team| team.id).collect();
                let mut composer = self.state.borrow_mut();
                let next = crate::new_composer::team_filter_change(&composer.team_filter, &raw, &ids);
                if next != composer.team_filter {
                    composer.team_filter = next;
                    composer.ensure_issue(cx);
                    composer.save_state(cx);
                }
                Ok(())
            }
            "pick" => {
                let slot = context["slot"].as_str().ok_or("no slot")?.to_string();
                let value = picked(payload, context).ok_or("no value")?;
                let mut composer = self.state.borrow_mut();
                match slot.as_str() {
                    "board" => {
                        let world = crate::scope_pill::world(None, cx);
                        let next = domain::scope_picker::scope_select_change(&world, domain::scope_picker::ScopeMode::TeamBoard, false, &value, None);
                        if let Some(board) = next.board_id {
                            composer.board = Some(board);
                            composer.ensure_issue(cx);
                        }
                    }
                    "model" => {
                        if let Some(agent) = composer.selected_agent(cx) {
                            if agent.model.is_none() && !value.is_empty() {
                                composer.agent_models.insert(agent.id, value);
                            }
                        }
                    }
                    slot => {
                        if let Some(issue) = composer.issue.as_mut() {
                            issue.pick(slot, &value, cx);
                        }
                    }
                }
                composer.save_state(cx);
                Ok(())
            }
            // The Composer's change: its text (the input event carries it too).
            "text" => {
                let text = context["text"].as_str().unwrap_or_default().to_string();
                let mut composer = self.state.borrow_mut();
                if composer.text != text {
                    composer.text = text.clone();
                    composer.note_tab(cx);
                    if composer.restored {
                        let state = composer.draft_state(cx);
                        composer.draft.set_state(&text, state, cx);
                        composer.draft.edited(&text, cx);
                    }
                }
                Ok(())
            }
            // The shell's files (its chooser, a paste, a drop): their paths.
            "ede-files" => {
                let paths: Vec<String> = payload.as_ref().and_then(|p| p["paths"].as_array()).map(|paths| paths.iter().filter_map(Value::as_str).map(String::from).collect()).unwrap_or_default();
                let room = MAX_FILES.saturating_sub(self.state.borrow().files.len());
                let (state, changed) = (self.state.clone(), self.changed.clone());
                // Read off the UI thread (a slow disk, a big picture's thumbnail).
                cx.spawn(async move |cx| {
                    let (loaded, mut refused) = cx.background_executor().spawn(async move { load(&paths, room) }).await;
                    let _ = cx.update(|cx| {
                        {
                            let mut composer = state.borrow_mut();
                            let Composer { files, next_file, .. } = &mut *composer;
                            admit(loaded, files, next_file, &mut refused);
                        }
                        if !refused.is_empty() {
                            crate::action_error::failed_action("attach", "the file", Some(format!("Not attached: {}", refused.join(", "))), cx);
                        }
                        changed(cx);
                    });
                })
                .detach();
                Ok(())
            }
            "unattach" => {
                let key = context["key"].as_u64().ok_or("no file")?;
                self.state.borrow_mut().files.retain(|file| file.key != key);
                Ok(())
            }
            // The shell opens its chooser itself; its picks come as `ede-files`.
            "attach" => Ok(()),
            "submit" => self.submit(cx),
            other => Err(format!("no composer action {other}")),
        }
    }

    /// Create (the Issue tab) or Send (an agent tab).
    fn submit(&self, cx: &mut App) -> Result<(), String> {
        let selected = {
            let composer = self.state.borrow();
            if composer.busy {
                return Ok(());
            }
            composer.selected(cx)
        };
        // #EXP-2974: a target that is gone or not in yet takes nothing; the
        // Composer emptied its field on submit, so the text comes back.
        {
            let mut composer = self.state.borrow_mut();
            if composer.tabs(cx).state != ComposerTargetState::Ready {
                composer.seed += 1;
                return Ok(());
            }
        }
        match selected.map(|tab| tab.kind) {
            Some(ComposerTabKind::Issue) | None => self.create_issue(cx),
            Some(ComposerTabKind::Agent) => self.send_to_agent(cx),
            Some(ComposerTabKind::Device) => Err("a device tab is the app's".into()),
        }
    }

    /// `create_issue`: the issue (title, the text as its description, the
    /// picks); the draft goes, the composer closes, the issue opens.
    fn create_issue(&self, cx: &mut App) -> Result<(), String> {
        let (mut input, board_team) = {
            let mut composer = self.state.borrow_mut();
            let title = composer.title.trim().to_string();
            let Some(board_id) = composer.board_id(cx).filter(|_| !title.is_empty()) else {
                return Err("a title and a board first".into());
            };
            let mut input = api::issues::IssuesCreateInput::new(board_id, title);
            composer.ensure_issue(cx);
            if let Some(issue) = &composer.issue {
                issue.apply_to_create(&mut input);
            }
            let description = composer.text.trim().to_string();
            if !description.is_empty() {
                input.description = Some(description);
            }
            composer.busy = true;
            (input, composer.board_team(cx))
        };
        let files = self.state.borrow().files.clone();
        let transport = crate::queries::attachment_transport(cx);
        let Some(trpc) = crate::queries::trpc_client(cx) else {
            self.state.borrow_mut().busy = false;
            crate::action_error::failed_action("create", "the issue", Some("Not signed in.".into()), cx);
            return Ok(());
        };
        let (state, changed, go) = (self.state.clone(), self.changed.clone(), self.go.clone());
        let board_id = input.board_id.clone();
        cx.spawn(async move |cx| {
            // The files first, each of them (they are the issue's Files): one
            // that fails leaves nothing created, and the next Create sends the rest.
            if let (Some(team), false) = (board_team.clone(), files.is_empty()) {
                let jobs = files
                    .iter()
                    .map(|file| api::attachment_upload::UploadJob {
                        key: file.key,
                        uploaded_id: file.uploaded.as_ref().filter(|(at, _)| *at == team).map(|(_, id)| id.clone()),
                        uploaded_name: None,
                        filename: file.name.clone(),
                        content_type: file.mime.clone(),
                        bytes: FileBytes(file.bytes.clone()),
                    })
                    .collect();
                let to = team.clone();
                let (landed, failed) = cx
                    .background_executor()
                    .spawn(async move {
                        api::attachment_upload::upload_every(jobs, |name, mime, bytes| match &transport {
                            Some(transport) => transport.upload_team_session_file(&to, name, mime, bytes),
                            None => Err(anyhow::anyhow!("Not signed in.")),
                        })
                    })
                    .await;
                for file in &mut state.borrow_mut().files {
                    if let Some((_, id, _)) = landed.iter().find(|(key, _, _)| *key == file.key) {
                        file.uploaded = Some((team.clone(), id.clone()));
                    }
                }
                if !failed.is_empty() {
                    let _ = cx.update(|cx| {
                        {
                            let mut composer = state.borrow_mut();
                            composer.busy = false;
                            composer.seed += 1;
                        }
                        crate::toast::show_in_active_window(crate::action_error::failed_uploads_named(&failed, cx), cx);
                        changed(cx);
                    });
                    return;
                }
                input.attachment_ids = Some(landed.into_iter().map(|(_, id, _)| id).collect());
            }
            let result = cx.background_executor().spawn(async move { api::issues::issues_create(&trpc, &input) }).await;
            let _ = cx.update(|cx| {
                state.borrow_mut().busy = false;
                match result {
                    Ok(output) => {
                        if let Some(team) = board_team.as_deref() {
                            crate::scope_pill::record(crate::scope_pill::Surface::Issue, team, Some(&board_id), cx);
                        }
                        state.borrow_mut().discard(cx);
                        let identifier = output.issue.identifier.clone().unwrap_or_else(|| output.issue.id.clone());
                        go(format!("issue:{identifier}"), cx);
                    }
                    Err(err) => {
                        // The Composer emptied its field on submit: the draft comes back.
                        state.borrow_mut().seed += 1;
                        crate::action_error::failed_action_err("create", "the issue", &err, cx);
                    }
                }
                changed(cx);
            });
        })
        .detach();
        Ok(())
    }

    /// An agent tab's send: ONE `sessions.send({agentId})` into the
    /// viewer's conversation with it; the composer closes onto it.
    fn send_to_agent(&self, cx: &mut App) -> Result<(), String> {
        let (agent, text, model) = {
            let composer = self.state.borrow();
            let Some(agent) = composer.selected_agent(cx) else { return Err("no agent".into()) };
            let text = composer.text.trim().to_string();
            if text.is_empty() {
                return Err("nothing to send".into());
            }
            let model = agent.model.is_none().then(|| composer.agent_models.get(&agent.id).cloned()).flatten();
            (agent, text, model)
        };
        let team_id = agent.team_id.clone().or_else(|| Composer::filter_teams(cx).first().map(|team| team.id.clone())).ok_or("no team")?;
        let Some(trpc) = crate::queries::trpc_client(cx) else {
            crate::action_error::failed_action("send", "the message", Some("Sign in and wait for sync before sending.".into()), cx);
            return Ok(());
        };
        let mut input = crate::chat_launch::agent_send_input(&team_id, &agent.id, &text, Vec::new());
        input.model = model;
        let files = self.state.borrow().files.clone();
        let transport = crate::queries::attachment_transport(cx);
        if !files.is_empty() && transport.is_none() {
            crate::action_error::failed_action("upload", "the attachment", None, cx);
            return Ok(());
        }
        self.state.borrow_mut().busy = true;
        let assistant = crate::teams_pick::is_my_assistant(&agent, cx);
        let (state, changed, go) = (self.state.clone(), self.changed.clone(), self.go.clone());
        cx.spawn(async move |cx| {
            // #EXP-1714: the files go up into the agent's team first, the
            // send names them (a failed upload is the toast, the files stay).
            let uploaded = cx
                .background_executor()
                .spawn(async move {
                    let mut ids = Vec::new();
                    if let Some(transport) = transport {
                        for file in &files {
                            ids.push(transport.upload_team_session_file(&team_id, &file.name, &file.mime, &file.bytes).map_err(|e| e.to_string())?.id);
                        }
                    }
                    Ok::<_, String>(ids)
                })
                .await;
            let ids = match uploaded {
                Ok(ids) => ids,
                Err(why) => {
                    let _ = cx.update(|cx| {
                        let mut composer = state.borrow_mut();
                        composer.busy = false;
                        composer.seed += 1;
                        drop(composer);
                        crate::action_error::failed_action("upload", "the attachment", Some(why), cx);
                        changed(cx);
                    });
                    return;
                }
            };
            input.attachment_ids = Some(ids).filter(|ids| !ids.is_empty());
            let plan = cx.update(|cx| crate::sealing::plan_send(&input, cx));
            let result = cx.background_executor().spawn(async move { crate::sealing::send_blocking(&trpc, &input, &plan) }).await;
            let _ = cx.update(|cx| {
                state.borrow_mut().busy = false;
                match result {
                    Ok(output) => {
                        state.borrow_mut().discard(cx);
                        let page = if assistant { crate::ede_chat::ASSISTANT_PAGE.to_string() } else { format!("{}{}", crate::ede_chat::CHAT_PREFIX, output.session_id) };
                        go(page, cx);
                    }
                    Err(err) => {
                        // The Composer emptied its field on submit: the text comes back.
                        state.borrow_mut().seed += 1;
                        crate::action_error::failed_action_err("send", "the message", &err, cx);
                    }
                }
                changed(cx);
            });
        })
        .detach();
        Ok(())
    }
}

/// #EDE-361: the demo page for eDE's goldens (`ede-shell/src/demo/
/// holder-docs.json`, `settings_bench::ede`): the composer on `tab` with a
/// title and a text, over a store the caller seeded, as `viewer` sees it.
#[cfg(test)]
pub(crate) fn demo_doc(viewer: &str, tab: &str, title: &str, text: &str, cx: &mut App) -> Value {
    let state = Rc::new(RefCell::new(Composer { viewer: Some(viewer.to_string()), tab_pick: Some(tab.to_string()), title: title.to_string(), text: text.to_string(), restored: true, ..Composer::default() }));
    let page = ComposerPage { state, changed: Rc::new(|_| {}), go: Rc::new(|_, _| {}), _watch: None };
    page.document(cx)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pick_reads_the_payload_then_the_context() {
        assert_eq!(picked(&Some(json!({"value": "b1"})), &json!({})), Some("b1".into()));
        assert_eq!(picked(&None, &json!({"value": "agent:a1"})), Some("agent:a1".into()));
        assert_eq!(picked(&Some(json!({"value": ["t1", "t2"]})), &json!({})), Some("t1,t2".into()));
        assert_eq!(picked(&None, &json!({})), None);
    }

    /// A scratch dir under the cache (never the shared /tmp).
    fn scratch() -> tempfile::TempDir {
        let cache = dirs::cache_dir().unwrap_or_else(std::env::temp_dir).join("exp-ui-tests");
        std::fs::create_dir_all(&cache).unwrap();
        tempfile::Builder::new().prefix("ede-composer-").tempdir_in(cache).unwrap()
    }

    #[test]
    fn files_stage_within_their_caps() {
        let dir = scratch();
        let shot = dir.path().join("shot.png");
        let mut png = Vec::new();
        image::RgbaImage::from_pixel(120, 80, image::Rgba([200, 40, 40, 255])).write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).unwrap();
        std::fs::write(&shot, &png).unwrap();
        let s = |p: &std::path::Path| p.to_string_lossy().to_string();
        let (loaded, refused) = load(&[s(&shot), s(dir.path()), s(&dir.path().join("gone.txt"))], MAX_FILES);
        assert_eq!(loaded.len(), 1, "a directory and a missing file are not files");
        assert_eq!(refused.len(), 2);
        assert_eq!(refused[1], "gone.txt", "refused by name");
        let (mut staged, mut next, mut over) = (Vec::new(), 0, Vec::new());
        admit(loaded, &mut staged, &mut next, &mut over);
        assert_eq!((staged[0].name.as_str(), staged[0].mime.as_str(), staged[0].bytes.as_slice()), ("shot.png", "image/png", png.as_slice()));
        let chip = staged[0].chip();
        let src = chip["slots"]["leading"]["props"]["src"].as_str().unwrap();
        assert!(src.starts_with("data:image/png;base64,") && src.len() < 8 * 1024, "a small thumbnail of the bytes");
        assert!(!chip.to_string().contains(&*dir.path().to_string_lossy()), "the path stays out of the document");
        let many: Vec<String> = (0..MAX_FILES + 1).map(|_| s(&shot)).collect();
        let (loaded, refused) = load(&many, MAX_FILES - staged.len());
        assert_eq!((loaded.len(), refused.len()), (MAX_FILES - 1, 2));
        admit(loaded, &mut staged, &mut next, &mut over);
        assert_eq!(staged.len(), MAX_FILES);
    }

    #[test]
    fn a_tile_decodes_only_the_named_picture_format() {
        let dir = scratch();
        let png = |w: u32, h: u32| {
            let mut out = Vec::new();
            image::RgbaImage::from_pixel(w, h, image::Rgba([10, 20, 30, 255])).write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png).unwrap();
            out
        };
        assert!(thumbnail(&png(64, 64), "image/png").is_some());
        // Another decoder's bytes behind a picture's name: no tile, still attached.
        let tiff = b"II*\0\x08\0\0\0\0\0".to_vec();
        let exr = vec![0x76, 0x2f, 0x31, 0x01, 2, 0, 0, 0, 0, 0];
        for (name, bytes) in [("tiff.png", tiff), ("exr.png", exr), ("png.jpg", png(64, 64)), ("big.png", png(9_000, 1))] {
            let path = dir.path().join(name);
            std::fs::write(&path, &bytes).unwrap();
            let (loaded, refused) = load(&[path.to_string_lossy().to_string()], MAX_FILES);
            assert!(refused.is_empty(), "{name} attaches");
            assert_eq!(loaded[0].bytes, bytes, "{name} uploads as it is");
            assert!(loaded[0].thumb.is_none(), "{name} has no tile");
        }
        assert!(thumbnail(&png(64, 64), "application/pdf").is_none());
    }

    #[test]
    fn a_named_file_is_opened_safely() {
        let dir = scratch();
        let real = dir.path().join("real.txt");
        std::fs::write(&real, b"hello").unwrap();
        assert_eq!(read_capped(&real, 16).unwrap(), b"hello");
        // A final symlink (swapped in for a file: /dev/zero) is refused.
        let link = dir.path().join("link.txt");
        std::os::unix::fs::symlink("/dev/zero", &link).unwrap();
        assert_eq!(read_capped(&link, 16), Err(Refused::NotAFile));
        let to_file = dir.path().join("to-file.txt");
        std::os::unix::fs::symlink(&real, &to_file).unwrap();
        assert_eq!(read_capped(&to_file, 16), Err(Refused::NotAFile), "no final symlink, even to a file");
        // A FIFO neither blocks nor reads.
        let fifo = dir.path().join("pipe.txt");
        let c = std::ffi::CString::new(fifo.to_string_lossy().as_bytes()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(c.as_ptr(), 0o600) }, 0);
        assert_eq!(read_capped(&fifo, 16), Err(Refused::NotAFile));
        // A device.
        assert_eq!(read_capped(std::path::Path::new("/dev/zero"), 16), Err(Refused::NotAFile));
        // procfs and sysfs: size 0, still refused.
        assert_eq!(read_capped(std::path::Path::new("/proc/self/environ"), 1 << 20), Err(Refused::Kernel));
        if std::path::Path::new("/sys/kernel/uevent_seqnum").exists() {
            assert_eq!(read_capped(std::path::Path::new("/sys/kernel/uevent_seqnum"), 1 << 20), Err(Refused::Kernel));
        }
        // Over the cap, as stat'ed.
        assert_eq!(read_capped(&real, 4), Err(Refused::TooBig));
    }

    #[test]
    #[ignore = "Flake: EDE-378"]
    fn a_file_growing_past_the_cap_is_refused() {
        let dir = scratch();
        let grows = dir.path().join("grows.log");
        std::fs::write(&grows, b"").unwrap();
        // fstat sees it within the cap; a writer then fills it while it is read.
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let writer = {
            let (grows, stop) = (grows.clone(), stop.clone());
            std::thread::spawn(move || {
                use std::io::Write as _;
                let mut f = std::fs::OpenOptions::new().append(true).open(&grows).unwrap();
                while !stop.load(std::sync::atomic::Ordering::Relaxed) {
                    let _ = f.write_all(&[b'x'; 4096]);
                }
            })
        };
        let cap = 64 * 1024;
        let mut outcome = None;
        for _ in 0..200 {
            match read_capped(&grows, cap) {
                Ok(bytes) => assert!(bytes.len() <= cap, "never more than the cap"),
                Err(e) => {
                    outcome = Some(e);
                    break;
                }
            }
        }
        stop.store(true, std::sync::atomic::Ordering::Relaxed);
        writer.join().unwrap();
        assert_eq!(outcome, Some(Refused::TooBig));
    }

    #[test]
    fn a_grouped_row_is_a_button_and_two_selects() {
        let tab = |value: &str, kind, label: &str| ComposerTab { value: value.into(), kind, label: label.into(), separator_before: false };
        let tabs = ComposerTabs {
            tabs: vec![tab("issue", ComposerTabKind::Issue, "Issue"), tab("agent:a1", ComposerTabKind::Agent, "Builder"), tab("agent:a2", ComposerTabKind::Agent, "Release")],
            selected: "issue".into(),
            state: ComposerTargetState::Ready,
            notice: None,
        };
        let row = composer_row(&tabs, ComposerFormFactor::Wide, false);
        let nodes: Vec<Value> = row.places.iter().map(|place| place_node(place, &tabs.tabs, &|_| "x".into(), &|_| None)).collect();
        assert_eq!(nodes[0]["on"]["press"]["event"], json!({"name": "tab", "context": {"value": "issue"}}));
        assert_eq!((nodes[1]["component"].as_str(), nodes[1]["props"]["placeholder"].as_str(), nodes[1]["props"]["value"].as_str()), (Some("Select"), Some("Builder"), Some("")));
    }

    #[test]
    fn a_bottom_select_is_subtle_and_named() {
        let node = select_node("status", json!({"options": []}));
        assert_eq!(node["props"]["triggerVariant"], "subtle");
        assert_eq!(node["props"]["name"], "new-composer-status");
        assert_eq!(node["on"]["change"]["event"]["context"]["slot"], "status");
    }
}
