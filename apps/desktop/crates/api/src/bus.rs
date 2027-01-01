//! #EDE-227: the session bus between eDE's shell and the login's holder
//! (`exponential-app`, the component the compositor starts; on any other
//! desktop the standalone app).
//!
//! - **Where:** a stream socket beside the app's link socket, `exp-desktop.bus`
//!   in its data directory (0600), bound by whoever holds `exp-desktop.lock`.
//!   The link socket (`exp-desktop.sock`, datagrams, one way) stays for the
//!   releases that only know it.
//! - **What:** request and reply, one JSON object per line each way. Every
//!   request gets exactly one reply, in order; a connection may carry many.
//!   An op this end does not know is answered [`Reply::Unsupported`], never
//!   dropped, so either end can be newer.
//! - **Who:** both ends read the other's peer credentials (`SO_PEERCRED`):
//!   a peer of another user is cut off before its first line is read, and
//!   a client talks to no holder of another user.
//! - **Raising a window:** [`Request::Open`] carries the launch token the
//!   shell minted for the press ([`ede_protocol`]'s `launch_token`); the
//!   holder hands it to xdg-activation, so its window takes the keyboard
//!   the way a launched app's does.
//!
//! - **Windows (#EDE-237):** in eDE mode every page of the app is a window
//!   of its own; [`Request::Windows`] long-polls what each one is (kind,
//!   concept icon, title, team: [`WindowMeta`]), so the shell's taskbar
//!   thumbnails and window list wear them. The holder keeps them on a
//!   [`WindowBoard`].
//!
//! - **Feeds (#EDE-258):** what the shell's start menu navigates, from the
//!   holder's store: [`Request::Feeds`] long-polls one JSON object (the
//!   IDE sidebar's tree, the recent chats, the Assistant's last messages,
//!   the account; the holder keeps it on a [`FeedBoard`]).
//!   [`Request::Page`] opens a page by its #EDE-237 window key,
//!   [`Request::Search`] ranks the holder's issues, [`Request::Ask`] sends a
//!   line to the viewer's Assistant. A reply may be large: a client reads
//!   one up to [`MAX_REPLY`].
//!
//! - **Sessions (#EDE-239):** the feeds also carry `sessions`, the IDE
//!   sidebar's Active band (each with its trace and its waiting card), the
//!   taskbar's session area. [`Request::Stop`] stops a chat's working
//!   sessions, [`Request::Answer`] answers its waiting card in place
//!   (approve or decline a plan, an option of a question), both as the IDE
//!   does them; [`Request::Ask`] lands in the Assistant's window.
//!
//! - **Voice (#EDE-267):** in eDE the shell's status icon is the voice
//!   tray: [`Request::Voice`] long-polls the holder's tray object
//!   (`etalk::voice::ede_voice_tray`, voice.json EDE TRAY) on a board of its
//!   own ([`VoiceBoard`], so a call's level tick never re-sends the feeds);
//!   [`Request::VoiceAct`] calls the Assistant, mutes or ends the call, or
//!   clicks a tray row. A holder before [`VERSION`] 5 answers both
//!   [`Reply::Unsupported`].
//!
//! - **Documents (#EDE-359):** a page of the holder the shell draws in a
//!   window of its own (System Settings' Exponential modules; #EDE-360 the
//!   Assistant's chat): [`Request::Doc`] long-polls the page `key`'s
//!   document, `{root, data, go}` (`root` = the app's own genUI tree, `null`
//!   when the shell draws the page from a document of its own; `data` = its
//!   data model; `go` = `{key, seq}`, a page the holder asks the shell to
//!   open next, a new `seq` each time), on a [`DocBoard`] (a few pages at
//!   once: the Settings window and a chat). [`Request::DocEvent`]
//!   hands the page an event its surface fired ([`DocEvent`]: an action, or
//!   a host-owned text edit), which the holder runs as its own window would.
//!   A holder before [`VERSION`] 6 answers both [`Reply::Unsupported`].
//!
//! - **The one tray (#EXP-2939):** the computer's tray (`exponential
//!   __tray`) shows the app's voice agent: [`Request::Tray`] long-polls the
//!   app's tray object (`ui::tray_host`) on a board of its own, and while
//!   somebody does, the app shows no icon itself; [`Request::TrayAct`]
//!   switches the microphone, presses a row or opens a page. The one part
//!   of the bus macOS and Windows serve too.
//! - **Windows** has no Unix sockets in the standard library: there the path
//!   is a file with a loopback port and a secret only this user can read
//!   ([`link`]); the secret is a connection's first line.

use std::{
    io::{self, BufRead, BufReader, Read as _, Write},
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use serde::{Deserialize, Serialize};

/// The bus socket's name in the app's data directory.
pub const SOCKET: &str = "exp-desktop.bus";

/// This end's version of the bus (in [`Reply::Hello`]).
pub const VERSION: u32 = 7;

/// The longest request line the holder reads (a link, a command, a token).
pub const MAX_LINE: usize = 64 * 1024;

/// #EDE-258: the longest reply line a client reads (the feeds).
pub const MAX_REPLY: usize = 8 * 1024 * 1024;

/// How long a client waits for the holder to take and answer a request.
pub const CALL_TIMEOUT: Duration = Duration::from_millis(1500);

/// How long the holder holds a [`Request::Windows`] that is up to date
/// before it answers with the same generation (a client's read timeout must
/// be longer: [`WINDOWS_TIMEOUT`]).
pub const WINDOWS_WAIT: Duration = Duration::from_secs(25);

/// A [`Request::Windows`] client's read timeout.
pub const WINDOWS_TIMEOUT: Duration = Duration::from_secs(30);

/// #EDE-258: [`WINDOWS_WAIT`] for [`Request::Feeds`].
pub const FEEDS_WAIT: Duration = Duration::from_secs(25);

/// A [`Request::Feeds`] client's read timeout.
pub const FEEDS_TIMEOUT: Duration = Duration::from_secs(30);

/// #EDE-267: [`WINDOWS_WAIT`] for [`Request::Voice`].
pub const VOICE_WAIT: Duration = Duration::from_secs(25);

/// A [`Request::Voice`] client's read timeout.
pub const VOICE_TIMEOUT: Duration = Duration::from_secs(30);

/// #EDE-359: [`WINDOWS_WAIT`] for [`Request::Doc`].
pub const DOC_WAIT: Duration = Duration::from_secs(25);

/// A [`Request::Doc`] client's read timeout.
pub const DOC_TIMEOUT: Duration = Duration::from_secs(30);

/// #EDE-267: the [`Request::VoiceAct`] actions.
pub const VOICE_ACTIONS: [&str; 4] = ["call", "mute", "end", "menu"];

/// How long the app holds a [`Request::Tray`]: short, so that it soon knows
/// when the tray is gone and shows its own icon again.
pub const TRAY_WAIT: Duration = Duration::from_secs(5);

/// How long the tray waits for that reply.
pub const TRAY_TIMEOUT: Duration = Duration::from_secs(10);

/// The acts of [`Request::TrayAct`]: `voice` = the microphone (`on`, `off`),
/// `menu` = a row by its id, `open` = the app, or its page `voice` / `device`.
pub const TRAY_ACTIONS: [&str; 3] = ["voice", "menu", "open"];

/// How long the holder holds a [`Request::Computer`]: short, it reads files
/// until then, also when the popup closed meanwhile.
pub const COMPUTER_WAIT: Duration = Duration::from_secs(5);

/// A [`Request::Computer`] client's read timeout.
pub const COMPUTER_TIMEOUT: Duration = Duration::from_secs(10);

/// The bus socket of the app whose data directory is `data_dir`.
pub fn socket_path(data_dir: &Path) -> PathBuf {
    data_dir.join(SOCKET)
}

/// #AOS-1: the daemon's pages socket in the machine's data directory. The
/// app's bus has one owner (a bind replaces the socket), so the daemon
/// answers [`Request::Doc`] / [`Request::DocEvent`] for [`DAEMON_PAGES`] on
/// a socket of its own, with or without the app (or Exponential).
pub const DAEMON_SOCKET: &str = "exp-daemon.bus";

/// The pages the daemon serves (never the app): the agents found on this
/// computer (as the setup shows them, then as Settings does), the ARC,
/// Computer use, Models and Local AI. Voice stays the app's (its one reader is the
/// app's talk host) until a local one exists (#AOS-51).
pub const DAEMON_PAGES: [&str; 6] = ["settings:coding-clis", "settings:clis", "settings:arc", "settings:computer-use", "settings:models", "settings:local-ai"];

/// The daemon's pages socket of `data_dir`.
pub fn daemon_socket_path(data_dir: &Path) -> PathBuf {
    data_dir.join(DAEMON_SOCKET)
}

/// Where page `key` is asked for: the daemon's socket for its pages, else
/// the app's bus.
pub fn socket_for(data_dir: &Path, key: &str) -> PathBuf {
    match DAEMON_PAGES.contains(&key) {
        true => daemon_socket_path(data_dir),
        false => socket_path(data_dir),
    }
}

/// What a client asks the holder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "kebab-case")]
pub enum Request {
    /// Who answers: [`Reply::Hello`].
    Hello,
    /// Open `link` (an `exponential://` link; #EDE-237: in eDE mode also an
    /// in-app URL, `https://<instance>/t/<team>/…`, landing on its page's
    /// own window), or with none bring a window up; the window it lands in comes to the front with
    /// `activation_token` (an xdg-activation token, one-shot).
    Open {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        link: Option<String>,
        #[serde(default, rename = "activationToken", skip_serializing_if = "Option::is_none")]
        activation_token: Option<String>,
    },
    /// What the shell asks of the login's account and install
    /// ([`crate::holder::Command`]).
    Holder { command: crate::holder::Command },
    /// The component asks a standalone app to hand the login over: it
    /// replies [`Reply::Done`] and quits; the component then takes the lock.
    /// The component itself refuses it.
    Handover,
    /// #EDE-237: the holder's windows ([`Reply::Windows`]). With `after` (a
    /// generation the client has) the holder answers once the windows
    /// changed past it, or after [`WINDOWS_WAIT`] with the same generation.
    Windows {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        after: Option<u64>,
    },
    /// #EDE-258: the start menu's feeds ([`Reply::Feeds`]), long-polled
    /// like [`Request::Windows`] ([`FEEDS_WAIT`]).
    Feeds {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        after: Option<u64>,
    },
    /// #EDE-258: focus the window holding the page `key` (an #EDE-237
    /// window key, `board:<id>`, `chat:<root>`, `home`, …), else open it;
    /// it comes to the front with `activation_token`. [`Reply::Done`], or
    /// [`Reply::Refused`] for a key that names no page.
    Page {
        key: String,
        #[serde(default, rename = "activationToken", skip_serializing_if = "Option::is_none")]
        activation_token: Option<String>,
    },
    /// #EDE-258: the holder's issues ranked for `query` ([`Reply::Search`]).
    Search { query: String },
    /// #EDE-258: send `text` to the viewer's Assistant; #EDE-239: its one
    /// window comes up (with `activation_token`, else in the background).
    /// [`Reply::Done`], or [`Reply::Refused`] with no Assistant.
    Ask {
        text: String,
        #[serde(default, rename = "activationToken", skip_serializing_if = "Option::is_none")]
        activation_token: Option<String>,
    },
    /// #EDE-239: stop the working sessions of the chat `root` (the IDE's
    /// Stop: `sessions.stop` each). [`Reply::Done`], or [`Reply::Refused`]
    /// for a chat with nothing working.
    Stop { root: String },
    /// #EDE-239: answer the waiting card `message_id` in place: a plan's
    /// `decision` (`approved` / `declined`), a question's `answer` (an
    /// option's label). [`Reply::Done`] once sent, or [`Reply::Refused`].
    Answer {
        #[serde(rename = "messageId")]
        message_id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        decision: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        answer: Option<String>,
    },
    /// #EDE-267: the voice tray object ([`Reply::Voice`]), long-polled like
    /// [`Request::Feeds`] ([`VOICE_WAIT`]) on its own board.
    Voice {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        after: Option<u64>,
    },
    /// #EDE-267: one of the tray's acts ([`VOICE_ACTIONS`]): `call` (the
    /// Assistant), `mute` (the call's toggle), `end` (End call / Cancel),
    /// `menu` with `item` = a menu row's value (the tray's own handler).
    /// [`Reply::Done`], or [`Reply::Refused`] with the reason.
    VoiceAct {
        action: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        item: Option<String>,
    },
    /// #EXP-2939: the app's tray object once it is newer than `after`.
    Tray {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        after: Option<u64>,
    },
    /// #EXP-2939: one of [`TRAY_ACTIONS`].
    TrayAct {
        action: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        item: Option<String>,
    },
    /// #EXP-2939: what runs on this computer, the rows of arcOS' device
    /// popup ([`Reply::Computer`]), once newer than `after`; asked only
    /// while the popup is open.
    Computer {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        after: Option<u64>,
    },
    /// #EXP-2939: the switch of the row `id` (`ci`, `voice`).
    /// [`Reply::Done`], or [`Reply::Refused`] with the reason.
    ComputerSwitch { id: String, on: bool },
    /// #EXP-2939: the ARC's page as a window, forward with the token.
    /// [`Reply::Done`], or [`Reply::Refused`] while no ARC is connected.
    ArcOpen {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        activation_token: Option<String>,
    },
    /// #EDE-359: the page `key`'s document ([`Reply::Doc`]), long-polled
    /// like [`Request::Feeds`] ([`DOC_WAIT`]). Keys: `settings:<module>`
    /// (`settings:agents`, `settings:agent:<id>`, …), #EDE-360 `assistant`,
    /// `chat:<root>`.
    Doc {
        key: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        after: Option<u64>,
    },
    /// #EDE-359: an event of the page `key`'s surface. [`Reply::Done`] once
    /// handed to the page (its write runs on the holder's time), or
    /// [`Reply::Refused`] (no such page shown).
    DocEvent { key: String, event: DocEvent },
}

/// #EDE-359: what a page's surface fired, as the holder's binding takes it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum DocEvent {
    /// A server event (A2UI `action`): its `name`, the interaction that
    /// fired it (`press`, `change`, …), the component, the resolved
    /// `context` and the component's payload (a Select's `{value}`).
    Action {
        name: String,
        #[serde(default)]
        event: String,
        #[serde(default, rename = "componentId")]
        component_id: String,
        #[serde(default)]
        context: serde_json::Value,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        payload: Option<serde_json::Value>,
    },
    /// A host-owned text edit of the field `name` (its `name` prop):
    /// `commit` = blur / Enter, else typing; `revision` grows per field.
    Input {
        name: String,
        #[serde(default, rename = "componentId")]
        component_id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        path: Option<String>,
        value: serde_json::Value,
        revision: u64,
        commit: bool,
    },
}

/// #EDE-237: what one window of the holder is. Its toplevel's title is
/// `title` and its app id the reply's `app_id`: that is how the shell finds
/// the window it describes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WindowMeta {
    /// The page the window holds (`issue:<id>`, `board:<id>`, `home`, …):
    /// one window per key.
    pub key: String,
    /// The page's kind (`issue`, `board`, `chat`, `device`, …).
    pub kind: String,
    /// The kind's concept icon (`packages/icons`, e.g. `ui-issue`).
    pub icon: String,
    pub title: String,
    /// The team the page is in, by name and id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub team: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub team_id: Option<String>,
}

/// Who holds the bus.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Role {
    /// `exponential-app`, eDE's component.
    Component,
    /// The app a person installed (AppImage, a package, macOS, Windows).
    Standalone,
}

/// The holder's answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "reply", rename_all = "kebab-case")]
pub enum Reply {
    Hello { version: u32, pid: u32, role: Role },
    /// Taken (a link is opened on the holder's own time).
    Done,
    /// Not done, and why.
    Refused { message: String },
    /// An op this holder does not know.
    Unsupported,
    /// #EDE-237: the holder's windows at `generation`, oldest first; its
    /// toplevels carry the app id `app_id`.
    Windows { generation: u64, #[serde(rename = "appId")] app_id: String, windows: Vec<WindowMeta> },
    /// #EDE-258: the feeds object at `generation`.
    Feeds { generation: u64, feeds: serde_json::Value },
    /// #EDE-258: the ranked issues, at most 8, each a start menu issue
    /// (`id`, `identifier`, `title`, `status`, `source`, `sourceId`,
    /// `sourceName`, `board`) plus its page `key` (`issue:<id>`).
    Search { issues: Vec<serde_json::Value> },
    /// #EDE-267: the voice tray object at `generation` (`null` until the
    /// holder published one: not eDE's component).
    Voice { generation: u64, voice: serde_json::Value },
    /// The app's tray object (#EXP-2939).
    Tray { generation: u64, tray: serde_json::Value },
    /// #EXP-2939: this computer's rows at `generation`.
    Computer { generation: u64, rows: serde_json::Value },
    /// #EDE-359: the page `key`'s document at `generation` (`null` while
    /// the holder has none for it: an unknown key, signed out).
    Doc { generation: u64, key: String, doc: serde_json::Value },
}

/// #EDE-237: the holder's windows as the bus hands them out: the
/// foreground [`WindowBoard::set`]s them, a [`Request::Windows`] waits on
/// them from a bus thread.
#[derive(Default)]
pub struct WindowBoard {
    state: std::sync::Mutex<(u64, Vec<WindowMeta>)>,
    changed: std::sync::Condvar,
}

impl WindowBoard {
    /// The windows now; a change bumps the generation and wakes the waits.
    pub fn set(&self, windows: Vec<WindowMeta>) {
        let Ok(mut state) = self.state.lock() else { return };
        if state.1 == windows {
            return;
        }
        state.0 += 1;
        state.1 = windows;
        self.changed.notify_all();
    }

    /// The generation and the windows, once the generation is past `after`
    /// (`None` = at once) or `wait` ran out.
    pub fn wait(&self, after: Option<u64>, wait: Duration) -> (u64, Vec<WindowMeta>) {
        let Ok(state) = self.state.lock() else { return (0, Vec::new()) };
        let state = match after {
            Some(after) => match self.changed.wait_timeout_while(state, wait, |state| state.0 <= after) {
                Ok((state, _)) => state,
                Err(poisoned) => poisoned.into_inner().0,
            },
            None => state,
        };
        (state.0, state.1.clone())
    }
}

/// #EDE-258: the start menu's feeds as the bus hands them out: the
/// foreground [`FeedBoard::set`]s them, a [`Request::Feeds`] waits on them
/// from a bus thread ([`WindowBoard`]'s twin).
pub struct FeedBoard {
    state: std::sync::Mutex<(u64, serde_json::Value)>,
    changed: std::sync::Condvar,
}

impl Default for FeedBoard {
    fn default() -> Self {
        FeedBoard { state: std::sync::Mutex::new((0, serde_json::Value::Null)), changed: std::sync::Condvar::new() }
    }
}

impl FeedBoard {
    /// The feeds now; a change bumps the generation and wakes the waits.
    pub fn set(&self, feeds: serde_json::Value) {
        let Ok(mut state) = self.state.lock() else { return };
        if state.1 == feeds {
            return;
        }
        state.0 += 1;
        state.1 = feeds;
        self.changed.notify_all();
    }

    /// The generation and the feeds, once the generation is past `after`
    /// (`None` = at once) or `wait` ran out. Nothing published = `null`.
    pub fn wait(&self, after: Option<u64>, wait: Duration) -> (u64, serde_json::Value) {
        let Ok(state) = self.state.lock() else { return (0, serde_json::Value::Null) };
        let state = match after {
            Some(after) => match self.changed.wait_timeout_while(state, wait, |state| state.0 <= after) {
                Ok((state, _)) => state,
                Err(poisoned) => poisoned.into_inner().0,
            },
            None => state,
        };
        (state.0, state.1.clone())
    }
}

/// #EDE-267: the voice tray object as the bus hands it out: a board of its
/// own ([`FeedBoard`]'s twin), so the call's level tick never wakes the
/// feeds' waits.
pub type VoiceBoard = FeedBoard;

/// #EDE-359: the pages the shell shows, as the bus hands them out: the
/// foreground [`DocBoard::set`]s a shown page's document; a [`Request::Doc`]
/// for a key not on the board asks the foreground to show it
/// ([`DocBoard::wants`]) and waits for it. The holder keeps a few pages
/// (the Settings window and a chat at once) and [`DocBoard::remove`]s one
/// it lets go.
#[derive(Default)]
pub struct DocBoard {
    /// (last generation, key → (generation, document))
    state: std::sync::Mutex<(u64, std::collections::HashMap<String, (u64, serde_json::Value)>)>,
    changed: std::sync::Condvar,
}

impl DocBoard {
    /// The page `key`'s document now; a change bumps its generation and
    /// wakes the waits.
    pub fn set(&self, key: &str, doc: serde_json::Value) {
        let Ok(mut state) = self.state.lock() else { return };
        if state.1.get(key).is_some_and(|(_, now)| *now == doc) {
            return;
        }
        state.0 += 1;
        let generation = state.0;
        state.1.insert(key.to_string(), (generation, doc));
        self.changed.notify_all();
    }

    /// The holder let the page go.
    pub fn remove(&self, key: &str) {
        if let Ok(mut state) = self.state.lock() {
            state.1.remove(key);
        }
    }

    /// `key` is not on the board: the foreground must show it.
    pub fn wants(&self, key: &str) -> bool {
        self.state.lock().map(|s| !s.1.contains_key(key)).unwrap_or(true)
    }

    /// The generation and `key`'s document, once the board has `key` past
    /// `after` (`None` = as soon as it has it) or `wait` ran out (not on
    /// the board = `null`).
    pub fn wait(&self, key: &str, after: Option<u64>, wait: Duration) -> (u64, serde_json::Value) {
        let Ok(state) = self.state.lock() else { return (0, serde_json::Value::Null) };
        let pending = |state: &mut (u64, std::collections::HashMap<String, (u64, serde_json::Value)>)| match state.1.get(key) {
            None => true,
            Some((generation, _)) => after.is_some_and(|after| *generation <= after),
        };
        let state = match self.changed.wait_timeout_while(state, wait, pending) {
            Ok((state, _)) => state,
            Err(poisoned) => poisoned.into_inner().0,
        };
        match state.1.get(key) {
            Some((generation, doc)) => (*generation, doc.clone()),
            None => (state.0, serde_json::Value::Null),
        }
    }
}

/// The other end of a bus connection, as the kernel says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Peer {
    pub pid: u32,
    pub uid: u32,
}

/// `stream`'s peer (`SO_PEERCRED`).
#[cfg(target_os = "linux")]
fn peer(stream: &link::Stream) -> io::Result<Peer> {
    use std::os::fd::AsRawFd as _;
    let mut cred = libc::ucred { pid: 0, uid: 0, gid: 0 };
    let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
    // Safety: a valid socket and an out buffer of the size we pass.
    let rc = unsafe { libc::getsockopt(stream.as_raw_fd(), libc::SOL_SOCKET, libc::SO_PEERCRED, (&mut cred as *mut libc::ucred).cast(), &mut len) };
    if rc != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(Peer { pid: cred.pid as u32, uid: cred.uid })
}

/// `stream`'s peer (`getpeereid`, `LOCAL_PEERPID`).
#[cfg(target_os = "macos")]
fn peer(stream: &link::Stream) -> io::Result<Peer> {
    use std::os::fd::AsRawFd as _;
    let (mut uid, mut gid) = (0, 0);
    // Safety: a valid socket and two out values.
    if unsafe { libc::getpeereid(stream.as_raw_fd(), &mut uid, &mut gid) } != 0 {
        return Err(io::Error::last_os_error());
    }
    let mut pid: libc::pid_t = 0;
    let mut len = std::mem::size_of::<libc::pid_t>() as libc::socklen_t;
    // Safety: a valid socket and an out buffer of the size we pass.
    if unsafe { libc::getsockopt(stream.as_raw_fd(), libc::SOL_LOCAL, libc::LOCAL_PEERPID, (&mut pid as *mut libc::pid_t).cast(), &mut len) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(Peer { pid: pid as u32, uid })
}

/// Windows: whoever knows the secret is this user ([`link`]).
#[cfg(windows)]
fn peer(_: &link::Stream) -> io::Result<Peer> {
    Ok(Peer { pid: 0, uid: own_uid() })
}

fn own_uid() -> u32 {
    // Safety: no arguments, cannot fail.
    #[cfg(unix)]
    return unsafe { libc::geteuid() };
    #[cfg(windows)]
    0
}

/// Is `peer` this user's own process?
pub fn same_user(peer: &Peer) -> bool {
    peer.uid == own_uid()
}

/// Reads one request line; `None` at the end of the stream.
fn read_line<T: for<'de> Deserialize<'de>>(reader: &mut impl BufRead) -> io::Result<Option<Result<T, String>>> {
    read_line_max(reader, MAX_LINE)
}

/// Reads one line of at most `max` bytes; `None` at the end of the stream.
fn read_line_max<T: for<'de> Deserialize<'de>>(reader: &mut impl BufRead, max: usize) -> io::Result<Option<Result<T, String>>> {
    let mut line = Vec::new();
    let n = reader.take(max as u64 + 1).read_until(b'\n', &mut line)?;
    if n == 0 {
        return Ok(None);
    }
    if line.last() != Some(&b'\n') {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "a line past the bus's limit"));
    }
    Ok(Some(serde_json::from_slice(&line).map_err(|e| e.to_string())))
}

fn write_line(stream: &mut impl Write, value: &impl Serialize) -> io::Result<()> {
    let mut line = serde_json::to_vec(value).map_err(io::Error::other)?;
    line.push(b'\n');
    stream.write_all(&line)?;
    stream.flush()
}

/// How a connection comes about: a Unix socket at the path.
#[cfg(unix)]
mod link {
    use std::{
        io,
        os::unix::{fs::PermissionsExt as _, net::UnixListener},
        path::Path,
        time::Duration,
    };

    pub type Stream = std::os::unix::net::UnixStream;

    pub struct Listener(UnixListener);

    pub struct Pending(Stream);

    impl Listener {
        pub fn bind(path: &Path) -> io::Result<Self> {
            let listener = UnixListener::bind(path)?;
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
            Ok(Self(listener))
        }

        pub fn accept(&self) -> io::Result<Pending> {
            Ok(Pending(self.0.accept()?.0))
        }
    }

    impl Pending {
        pub fn admit(self) -> io::Result<Stream> {
            Ok(self.0)
        }
    }

    pub fn connect(path: &Path, _: Duration) -> io::Result<Stream> {
        Stream::connect(path)
    }
}

/// How a connection comes about on Windows: loopback TCP, whose port and
/// secret are in the file at the path.
#[cfg(any(windows, test))]
#[path = "bus_tcp.rs"]
mod tcp;
#[cfg(windows)]
use tcp as link;

/// Answers the requests on one connection with `handle` until it ends.
fn serve_connection(stream: link::Stream, handle: &(dyn Fn(&Peer, Request) -> Reply + Send + Sync)) -> io::Result<()> {
    let peer = peer(&stream)?;
    if !same_user(&peer) {
        return Err(io::Error::new(io::ErrorKind::PermissionDenied, format!("a bus peer of uid {} (pid {})", peer.uid, peer.pid)));
    }
    let mut writer = stream.try_clone()?;
    let mut reader = BufReader::new(stream);
    while let Some(request) = read_line::<Request>(&mut reader)? {
        let reply = match request {
            Ok(request) => handle(&peer, request),
            Err(_) => Reply::Unsupported,
        };
        write_line(&mut writer, &reply)?;
    }
    Ok(())
}

/// Binds the bus at `path` (a dead holder's socket file goes first: call
/// it holding the lock) and answers every connection with `handle`, each on
/// a thread of its own.
pub fn serve(path: &Path, handle: impl Fn(&Peer, Request) -> Reply + Send + Sync + 'static) -> io::Result<()> {
    let _ = std::fs::remove_file(path);
    let listener = link::Listener::bind(path)?;
    let handle: Arc<dyn Fn(&Peer, Request) -> Reply + Send + Sync> = Arc::new(handle);
    std::thread::Builder::new().name("exp-bus".into()).spawn(move || {
        loop {
            let Ok(pending) = listener.accept() else { continue };
            let handle = handle.clone();
            let _ = std::thread::Builder::new().name("exp-bus-conn".into()).spawn(move || {
                if let Err(err) = pending.admit().and_then(|stream| serve_connection(stream, &*handle)) {
                    log::info!("[bus] a connection ended: {err}");
                }
            });
        }
    })?;
    Ok(())
}

/// A client's connection to the holder.
pub struct Client {
    reader: BufReader<link::Stream>,
    writer: link::Stream,
    /// The holder, as the kernel says.
    pub holder: Peer,
}

impl Client {
    /// Connects to the bus at `path`; refuses a holder of another user.
    pub fn connect(path: &Path, timeout: Duration) -> io::Result<Client> {
        let stream = link::connect(path, timeout)?;
        stream.set_read_timeout(Some(timeout))?;
        stream.set_write_timeout(Some(timeout))?;
        let holder = peer(&stream)?;
        if !same_user(&holder) {
            return Err(io::Error::new(io::ErrorKind::PermissionDenied, format!("the bus is held by uid {}", holder.uid)));
        }
        Ok(Client { writer: stream.try_clone()?, reader: BufReader::new(stream), holder })
    }

    /// One request, its reply.
    pub fn call(&mut self, request: &Request) -> io::Result<Reply> {
        write_line(&mut self.writer, request)?;
        match read_line_max::<Reply>(&mut self.reader, MAX_REPLY)? {
            Some(Ok(reply)) => Ok(reply),
            // A reply this end does not know (a newer holder).
            Some(Err(_)) => Ok(Reply::Unsupported),
            None => Err(io::Error::new(io::ErrorKind::UnexpectedEof, "the holder closed the bus")),
        }
    }
}

impl Client {
    /// #EXP-2939: the app's tray object once it is newer than `after`; `None`
    /// = an app that has none yet.
    pub fn tray(&mut self, after: Option<u64>) -> io::Result<Option<(u64, serde_json::Value)>> {
        Ok(match self.call(&Request::Tray { after })? {
            Reply::Tray { generation, tray } => Some((generation, tray)),
            _ => None,
        })
    }
}

/// #EXP-2939: one of [`TRAY_ACTIONS`]; the inner `Err` = why the app refused.
pub fn tray_act(path: &Path, action: &str, item: Option<&str>) -> io::Result<Result<(), String>> {
    let request = Request::TrayAct { action: action.to_string(), item: item.map(str::to_string) };
    Ok(match call(path, &request)? {
        Reply::Done => Ok(()),
        Reply::Refused { message } => Err(message),
        Reply::Unsupported => Err("unsupported".into()),
        other => Err(format!("unexpected reply {other:?}")),
    })
}

impl Client {
    /// #EXP-2939: this computer's rows past `after` (connect with
    /// [`COMPUTER_TIMEOUT`]); `None` = a holder without them.
    pub fn computer(&mut self, after: Option<u64>) -> io::Result<Option<(u64, serde_json::Value)>> {
        Ok(match self.call(&Request::Computer { after })? {
            Reply::Computer { generation, rows } => Some((generation, rows)),
            _ => None,
        })
    }
}

/// #EXP-2939: a row's switch; the inner `Err` = why it was refused.
pub fn computer_switch(path: &Path, id: &str, on: bool) -> io::Result<Result<(), String>> {
    Ok(match call(path, &Request::ComputerSwitch { id: id.to_string(), on })? {
        Reply::Done => Ok(()),
        Reply::Refused { message } => Err(message),
        Reply::Unsupported => Err("The Exponential app is too old for this".into()),
        other => Err(format!("unexpected reply {other:?}")),
    })
}

/// #EXP-2939: opens the ARC's window; the inner `Err` = why there is none.
pub fn arc_open(path: &Path, activation_token: Option<String>) -> io::Result<Result<(), String>> {
    Ok(match call(path, &Request::ArcOpen { activation_token })? {
        Reply::Done => Ok(()),
        Reply::Refused { message } => Err(message),
        other => Err(format!("unexpected reply {other:?}")),
    })
}

/// One request to the holder at `path` on a connection of its own.
pub fn call(path: &Path, request: &Request) -> io::Result<Reply> {
    Client::connect(path, CALL_TIMEOUT)?.call(request)
}

impl Client {
    /// #EDE-267: the voice tray object past `after` (connect with
    /// [`VOICE_TIMEOUT`]); `None` = the holder does not serve it (an older
    /// one, or a refusal).
    pub fn voice(&mut self, after: Option<u64>) -> io::Result<Option<(u64, serde_json::Value)>> {
        Ok(match self.call(&Request::Voice { after })? {
            Reply::Voice { generation, voice } => Some((generation, voice)),
            _ => None,
        })
    }
}

/// #EDE-267: one tray act on a connection of its own: `Ok(Ok(()))` done,
/// `Ok(Err(reason))` refused (an older holder: `unsupported`).
pub fn voice_act(path: &Path, action: &str, item: Option<&str>) -> io::Result<Result<(), String>> {
    let request = Request::VoiceAct { action: action.to_string(), item: item.map(str::to_string) };
    Ok(match call(path, &request)? {
        Reply::Done => Ok(()),
        Reply::Refused { message } => Err(message),
        Reply::Unsupported => Err("unsupported".into()),
        other => Err(format!("unexpected reply {other:?}")),
    })
}

impl Client {
    /// #EDE-359: the page `key`'s document past `after` (connect with
    /// [`DOC_TIMEOUT`]); `None` = the holder does not serve documents (an
    /// older one, or a refusal).
    pub fn doc(&mut self, key: &str, after: Option<u64>) -> io::Result<Option<(u64, serde_json::Value)>> {
        Ok(match self.call(&Request::Doc { key: key.to_string(), after })? {
            Reply::Doc { generation, key: got, doc } if got == key => Some((generation, doc)),
            _ => None,
        })
    }
}

/// #EDE-359: one page event on a connection of its own: `Ok(Ok(()))`
/// handed over, `Ok(Err(reason))` refused (an older holder: `unsupported`).
pub fn doc_event(path: &Path, key: &str, event: DocEvent) -> io::Result<Result<(), String>> {
    Ok(match call(path, &Request::DocEvent { key: key.to_string(), event })? {
        Reply::Done => Ok(()),
        Reply::Refused { message } => Err(message),
        Reply::Unsupported => Err("unsupported".into()),
        other => Err(format!("unexpected reply {other:?}")),
    })
}

#[cfg(all(test, unix))]
mod tests {
    use std::os::unix::fs::PermissionsExt as _;

    use super::*;

    #[test]
    fn doc_and_doc_event_keep_their_wire_shape() {
        let doc = Request::Doc { key: "settings:agents".into(), after: Some(3) };
        assert_eq!(serde_json::to_value(&doc).unwrap(), serde_json::json!({"op": "doc", "key": "settings:agents", "after": 3}));
        let action = Request::DocEvent { key: "settings:agents".into(), event: DocEvent::Action { name: "lead".into(), event: "change".into(), component_id: "lead".into(), context: serde_json::json!({}), payload: Some(serde_json::json!({"value": "u1"})) } };
        assert_eq!(
            serde_json::to_value(&action).unwrap(),
            serde_json::json!({"op": "doc-event", "key": "settings:agents", "event": {"kind": "action", "name": "lead", "event": "change", "componentId": "lead", "context": {}, "payload": {"value": "u1"}}})
        );
        let input = DocEvent::Input { name: "path".into(), component_id: "p".into(), path: None, value: serde_json::json!("/usr/bin/claude"), revision: 2, commit: true };
        assert_eq!(serde_json::to_value(&input).unwrap(), serde_json::json!({"kind": "input", "name": "path", "componentId": "p", "value": "/usr/bin/claude", "revision": 2, "commit": true}));
        let reply = Reply::Doc { generation: 1, key: "assistant".into(), doc: serde_json::json!({"root": null, "data": {}}) };
        assert_eq!(serde_json::to_value(&reply).unwrap(), serde_json::json!({"reply": "doc", "generation": 1, "key": "assistant", "doc": {"root": null, "data": {}}}));
    }

    #[test]
    fn the_tray_keeps_its_wire_shape() {
        assert_eq!(serde_json::to_value(Request::Tray { after: None }).unwrap(), serde_json::json!({"op": "tray"}));
        assert_eq!(serde_json::to_value(Request::Tray { after: Some(2) }).unwrap(), serde_json::json!({"op": "tray", "after": 2}));
        assert_eq!(serde_json::to_value(Request::Computer { after: None }).unwrap(), serde_json::json!({"op": "computer"}));
        assert_eq!(serde_json::to_value(Request::ArcOpen { activation_token: None }).unwrap(), serde_json::json!({"op": "arc-open"}));
        assert_eq!(serde_json::to_value(Request::ComputerSwitch { id: "ci".into(), on: false }).unwrap(), serde_json::json!({"op": "computer-switch", "id": "ci", "on": false}));
        let act = Request::TrayAct { action: "voice".into(), item: Some("off".into()) };
        assert_eq!(serde_json::to_value(&act).unwrap(), serde_json::json!({"op": "tray-act", "action": "voice", "item": "off"}));
        let reply = Reply::Tray { generation: 4, tray: serde_json::json!({"on": true}) };
        assert_eq!(serde_json::to_value(&reply).unwrap(), serde_json::json!({"reply": "tray", "generation": 4, "tray": {"on": true}}));
    }

    #[test]
    fn a_doc_wait_answers_for_its_page_only() {
        let board = Arc::new(DocBoard::default());
        assert!(board.wants("settings:agents"));
        assert_eq!(board.wait("settings:agents", None, Duration::from_millis(10)).1, serde_json::Value::Null, "not shown: null once it runs out");
        board.set("settings:agents", serde_json::json!({"data": 1}));
        assert!(!board.wants("settings:agents"));
        assert_eq!(board.wait("settings:agents", None, Duration::from_millis(10)), (1, serde_json::json!({"data": 1})));
        let waiting = {
            let board = board.clone();
            std::thread::spawn(move || board.wait("settings:agents", Some(1), Duration::from_secs(5)))
        };
        std::thread::sleep(Duration::from_millis(20));
        board.set("settings:agents", serde_json::json!({"data": 1}));
        board.set("assistant", serde_json::json!({"data": 9}));
        board.set("settings:agents", serde_json::json!({"data": 2}));
        assert_eq!(waiting.join().unwrap(), (3, serde_json::json!({"data": 2})), "another page's change does not answer it");
        assert_eq!(board.wait("assistant", Some(2), Duration::from_millis(10)), (2, serde_json::json!({"data": 9})), "two pages at once");
        board.remove("assistant");
        assert!(board.wants("assistant"));
    }

    fn dir() -> PathBuf {
        // Short: a socket's path has 104 bytes on macOS.
        let dir = std::env::temp_dir().join(format!("exp-bus-{}", &uuid::Uuid::new_v4().simple().to_string()[..12]));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn requests_and_replies_keep_their_wire_shape() {
        let open = Request::Open { link: Some("exponential://issue/EXP-1".into()), activation_token: Some("t0k".into()) };
        assert_eq!(serde_json::to_value(&open).unwrap(), serde_json::json!({"op": "open", "link": "exponential://issue/EXP-1", "activationToken": "t0k"}));
        assert_eq!(serde_json::to_value(Request::Open { link: None, activation_token: None }).unwrap(), serde_json::json!({"op": "open"}));
        let holder = Request::Holder { command: crate::holder::Command::SignOut { account: "a".into() } };
        assert_eq!(serde_json::to_value(&holder).unwrap(), serde_json::json!({"op": "holder", "command": {"do": "sign-out", "account": "a"}}));
        assert_eq!(serde_json::to_value(Reply::Hello { version: 1, pid: 7, role: Role::Component }).unwrap(), serde_json::json!({"reply": "hello", "version": 1, "pid": 7, "role": "component"}));
        assert_eq!(serde_json::from_value::<Reply>(serde_json::json!({"reply": "done"})).unwrap(), Reply::Done);
    }

    #[test]
    fn every_request_gets_its_reply_and_an_unknown_op_says_so() {
        let dir = dir();
        let path = socket_path(&dir);
        let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
        let log = seen.clone();
        serve(&path, move |peer, request| {
            assert_eq!(peer.pid, std::process::id(), "the peer's pid is the kernel's");
            log.lock().unwrap().push(request.clone());
            match request {
                Request::Hello => Reply::Hello { version: VERSION, pid: std::process::id(), role: Role::Standalone },
                Request::Handover => Reply::Refused { message: "no".into() },
                _ => Reply::Done,
            }
        })
        .unwrap();
        assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        let mut client = Client::connect(&path, CALL_TIMEOUT).unwrap();
        assert_eq!(client.holder.pid, std::process::id());
        assert_eq!(client.call(&Request::Hello).unwrap(), Reply::Hello { version: VERSION, pid: std::process::id(), role: Role::Standalone });
        let open = Request::Open { link: None, activation_token: Some("tok".into()) };
        assert_eq!(client.call(&open).unwrap(), Reply::Done);
        assert_eq!(client.call(&Request::Handover).unwrap(), Reply::Refused { message: "no".into() });
        // A newer client's op: answered, the connection stays.
        write_line(&mut client.writer, &serde_json::json!({"op": "later-phase"})).unwrap();
        assert_eq!(read_line::<Reply>(&mut client.reader).unwrap().unwrap().unwrap(), Reply::Unsupported);
        assert_eq!(client.call(&Request::Hello).unwrap(), Reply::Hello { version: VERSION, pid: std::process::id(), role: Role::Standalone });
        assert_eq!(seen.lock().unwrap().len(), 4, "the unknown op never reached the handler");
        // A one-shot call.
        assert_eq!(call(&path, &open).unwrap(), Reply::Done);
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn meta(key: &str) -> WindowMeta {
        WindowMeta { key: key.into(), kind: "issue".into(), icon: "ui-issue".into(), title: key.into(), team: Some("Exponential".into()), team_id: Some("t1".into()) }
    }

    #[test]
    fn windows_keep_their_wire_shape() {
        assert_eq!(serde_json::to_value(Request::Windows { after: None }).unwrap(), serde_json::json!({"op": "windows"}));
        assert_eq!(serde_json::to_value(Request::Windows { after: Some(3) }).unwrap(), serde_json::json!({"op": "windows", "after": 3}));
        let reply = Reply::Windows { generation: 4, app_id: "at.exponential.Desktop".into(), windows: vec![meta("issue:i1")] };
        assert_eq!(
            serde_json::to_value(&reply).unwrap(),
            serde_json::json!({"reply": "windows", "generation": 4, "appId": "at.exponential.Desktop", "windows": [{"key": "issue:i1", "kind": "issue", "icon": "ui-issue", "title": "issue:i1", "team": "Exponential", "teamId": "t1"}]})
        );
    }

    #[test]
    fn a_windows_wait_answers_on_a_change_or_when_it_runs_out() {
        let board = Arc::new(WindowBoard::default());
        assert_eq!(board.wait(None, Duration::ZERO), (0, Vec::new()));
        board.set(vec![meta("a")]);
        board.set(vec![meta("a")]);
        assert_eq!(board.wait(None, Duration::ZERO).0, 1, "the same windows are no change");
        // Up to date: held until the wait runs out, same generation.
        let started = std::time::Instant::now();
        assert_eq!(board.wait(Some(1), Duration::from_millis(50)).0, 1);
        assert!(started.elapsed() >= Duration::from_millis(50));
        // A change wakes a held wait.
        let waiter = { let board = board.clone(); std::thread::spawn(move || board.wait(Some(1), Duration::from_secs(10))) };
        std::thread::sleep(Duration::from_millis(30));
        board.set(vec![meta("a"), meta("b")]);
        let (generation, windows) = waiter.join().unwrap();
        assert_eq!((generation, windows.len()), (2, 2));
    }

    #[test]
    fn feeds_page_search_and_ask_keep_their_wire_shape() {
        assert_eq!(serde_json::to_value(Request::Feeds { after: None }).unwrap(), serde_json::json!({"op": "feeds"}));
        assert_eq!(serde_json::to_value(Request::Feeds { after: Some(2) }).unwrap(), serde_json::json!({"op": "feeds", "after": 2}));
        let page = Request::Page { key: "board:b1".into(), activation_token: Some("t0k".into()) };
        assert_eq!(serde_json::to_value(&page).unwrap(), serde_json::json!({"op": "page", "key": "board:b1", "activationToken": "t0k"}));
        assert_eq!(serde_json::from_value::<Request>(serde_json::json!({"op": "page", "key": "home"})).unwrap(), Request::Page { key: "home".into(), activation_token: None });
        assert_eq!(serde_json::to_value(Request::Search { query: "crash".into() }).unwrap(), serde_json::json!({"op": "search", "query": "crash"}));
        let ask = Request::Ask { text: "hi".into(), activation_token: None };
        assert_eq!(serde_json::to_value(&ask).unwrap(), serde_json::json!({"op": "ask", "text": "hi"}));
        let feeds = serde_json::json!({"tree": [], "recents": [], "assistant": null, "account": null, "onLocal": false});
        assert_eq!(
            serde_json::to_value(Reply::Feeds { generation: 5, feeds: feeds.clone() }).unwrap(),
            serde_json::json!({"reply": "feeds", "generation": 5, "feeds": feeds})
        );
        let issue = serde_json::json!({"id": "i1", "identifier": "EXP-1", "title": "A", "status": "backlog", "source": "team", "sourceId": "t1", "sourceName": "Exponential", "board": "Core", "key": "issue:i1"});
        let search = Reply::Search { issues: vec![issue.clone()] };
        assert_eq!(serde_json::to_value(&search).unwrap(), serde_json::json!({"reply": "search", "issues": [issue]}));
        assert_eq!(serde_json::from_value::<Reply>(serde_json::to_value(&search).unwrap()).unwrap(), search);
    }

    #[test]
    fn stop_and_answer_keep_their_wire_shape() {
        assert_eq!(serde_json::to_value(Request::Stop { root: "r1".into() }).unwrap(), serde_json::json!({"op": "stop", "root": "r1"}));
        let approve = Request::Answer { message_id: "m1".into(), decision: Some("approved".into()), answer: None };
        assert_eq!(serde_json::to_value(&approve).unwrap(), serde_json::json!({"op": "answer", "messageId": "m1", "decision": "approved"}));
        let pick = serde_json::json!({"op": "answer", "messageId": "m2", "answer": "Yes"});
        assert_eq!(serde_json::from_value::<Request>(pick).unwrap(), Request::Answer { message_id: "m2".into(), decision: None, answer: Some("Yes".into()) });
    }

    #[test]
    fn a_feeds_wait_answers_on_a_change_or_when_it_runs_out() {
        let board = Arc::new(FeedBoard::default());
        assert_eq!(board.wait(None, Duration::ZERO), (0, serde_json::Value::Null));
        board.set(serde_json::json!({"tree": []}));
        board.set(serde_json::json!({"tree": []}));
        assert_eq!(board.wait(None, Duration::ZERO).0, 1, "the same feeds are no change");
        let started = std::time::Instant::now();
        assert_eq!(board.wait(Some(1), Duration::from_millis(50)).0, 1);
        assert!(started.elapsed() >= Duration::from_millis(50));
        let waiter = { let board = board.clone(); std::thread::spawn(move || board.wait(Some(1), Duration::from_secs(10))) };
        std::thread::sleep(Duration::from_millis(30));
        board.set(serde_json::json!({"tree": [1]}));
        let (generation, feeds) = waiter.join().unwrap();
        assert_eq!((generation, feeds), (2, serde_json::json!({"tree": [1]})));
    }

    #[test]
    fn voice_and_voice_act_keep_their_wire_shape() {
        assert_eq!(serde_json::to_value(Request::Voice { after: None }).unwrap(), serde_json::json!({"op": "voice"}));
        assert_eq!(serde_json::to_value(Request::Voice { after: Some(7) }).unwrap(), serde_json::json!({"op": "voice", "after": 7}));
        let mute = Request::VoiceAct { action: "mute".into(), item: None };
        assert_eq!(serde_json::to_value(&mute).unwrap(), serde_json::json!({"op": "voice-act", "action": "mute"}));
        let menu = serde_json::json!({"op": "voice-act", "action": "menu", "item": "wakeWord"});
        assert_eq!(serde_json::from_value::<Request>(menu.clone()).unwrap(), Request::VoiceAct { action: "menu".into(), item: Some("wakeWord".into()) });
        assert_eq!(serde_json::to_value(serde_json::from_value::<Request>(menu.clone()).unwrap()).unwrap(), menu);
        let voice = serde_json::json!({"show": true, "dot": "none", "agent": "Max", "level": 0.42});
        let reply = Reply::Voice { generation: 3, voice: voice.clone() };
        assert_eq!(serde_json::to_value(&reply).unwrap(), serde_json::json!({"reply": "voice", "generation": 3, "voice": voice}));
        assert_eq!(serde_json::from_value::<Reply>(serde_json::to_value(&reply).unwrap()).unwrap(), reply);
        assert!(VOICE_ACTIONS.contains(&"menu"));
    }

    #[test]
    fn the_voice_helpers_read_their_replies_and_an_old_holder_refuses() {
        let (dir, old_dir) = (dir(), dir());
        let path = socket_path(&dir);
        serve(&path, |_, request| match request {
            Request::Voice { after } => Reply::Voice { generation: after.unwrap_or(0) + 1, voice: serde_json::json!({"show": true}) },
            Request::VoiceAct { action, .. } if action == "end" => Reply::Refused { message: "no call".into() },
            Request::VoiceAct { .. } => Reply::Done,
            _ => Reply::Unsupported,
        })
        .unwrap();
        let mut client = Client::connect(&path, VOICE_TIMEOUT).unwrap();
        assert_eq!(client.voice(Some(4)).unwrap(), Some((5, serde_json::json!({"show": true}))));
        assert_eq!(voice_act(&path, "mute", None).unwrap(), Ok(()));
        assert_eq!(voice_act(&path, "end", None).unwrap(), Err("no call".into()));
        // A holder before version 5: the new ops are unknown, answered.
        let old = socket_path(&old_dir);
        serve(&old, |_, _| Reply::Unsupported).unwrap();
        assert_eq!(Client::connect(&old, VOICE_TIMEOUT).unwrap().voice(None).unwrap(), None);
        assert_eq!(voice_act(&old, "call", None).unwrap(), Err("unsupported".into()));
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&old_dir);
    }

    #[test]
    fn a_voice_board_is_its_own() {
        let feeds = FeedBoard::default();
        let voice = VoiceBoard::default();
        voice.set(serde_json::json!({"level": 0.1}));
        voice.set(serde_json::json!({"level": 0.1}));
        voice.set(serde_json::json!({"level": 0.2}));
        assert_eq!(voice.wait(None, Duration::ZERO).0, 2, "an equal object is no change");
        assert_eq!(feeds.wait(None, Duration::ZERO).0, 0, "the level never moves the feeds");
    }

    #[test]
    fn a_client_reads_a_reply_past_the_request_limit() {
        let dir = dir();
        let path = socket_path(&dir);
        let big = serde_json::json!({"blob": "x".repeat(MAX_LINE * 4)});
        let feeds = big.clone();
        serve(&path, move |_, _| Reply::Feeds { generation: 1, feeds: feeds.clone() }).unwrap();
        let reply = call(&path, &Request::Feeds { after: None }).unwrap();
        assert_eq!(reply, Reply::Feeds { generation: 1, feeds: big });
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_line_past_the_limit_ends_the_connection() {
        let dir = dir();
        let path = socket_path(&dir);
        serve(&path, |_, _| Reply::Done).unwrap();
        let mut client = Client::connect(&path, CALL_TIMEOUT).unwrap();
        let long = Request::Open { link: Some("x".repeat(MAX_LINE + 10)), activation_token: None };
        assert!(client.call(&long).is_err(), "no reply to an endless line");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn nobody_listening_is_an_error_not_a_wait() {
        let dir = dir();
        assert!(call(&socket_path(&dir), &Request::Hello).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
