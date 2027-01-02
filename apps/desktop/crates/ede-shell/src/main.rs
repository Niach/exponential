//! `arcos-shell`: eDE's shell, drawn from genUI documents on disk (#EDE-10).
//! Its own process next to `arcos-compositor`: a wlr-layer-shell client
//! (gpui's `WindowKind::LayerShell`) painting eui-gpui surfaces, so a shell
//! crash never takes the session down and the compositor never links gpui.
//!
//! Since #EDE-50 the shell is `compositor + uicore`: the pure shell model
//! (`uicore-model`: the taskbar's groups and pins, the start menu,
//! Alt-Tab), what the documents bind (`uicore-data`: the [`Feed`], the
//! desktop entries, the window list as reducer events) and the gpui host
//! (`uicore-gpui`: [`Surfaces`], one layer-shell surface per document, popup
//! documents and hosted Popover / Menu layers as `xdg_popup`s) are crates the
//! IDE will host too. This binary is what is eDE-specific: the ede-protocol
//! connection, the session's notification server and tray host ([`dbus`]),
//! the services socket, the hotkeys, the `ede_*` host functions.
//!
//! The documents come from `arcos-ui` (`$EDE_UI_DIR`, else
//! `~/.config/arcos/ui`; the supervisor `arcos-ui supervise --
//! arcos-shell` hands the directory over and owns the history): every
//! document with a layer `surface` header is a layer surface, every popup
//! document opens from its anchor component in its parent as an `xdg_popup`
//! of that surface. A change on disk redraws the surface; after each draw the
//! shell prints the document's frame line on stdout, which is how the
//! supervisor knows an edit reached the screen. The data every document may
//! bind: `/time` + `/date` + `/dateText` (local), `/windows` (the active workspace's
//! windows over ede-protocol: id, title, app, focused, minimized), `/shell`
//! (the model: taskbar buttons, workspaces, the start menu's categories
//! and apps, Alt-Tab), `/apps` + `/query` (the launcher), `/switcher`
//! (Alt+Tab with thumbnails), `/previews` (a taskbar group's windows with
//! thumbnails), `/osd`, `/notifications` (#EDE-65: with the accounts'
//! unread inbox merged in), `/needsYou`, `/tray` (#EDE-252: each item's dbusmenu as Menu `items`),
//! `/services/<domain>` (#EDE-316: a person-only domain's under
//! `/personOnly/<domain>`, for the built-in documents alone, [`person_only`]), `/outputs`, `/config`, `/user`. The host functions a
//! document may call are the `ede_*` names its `surface.functions` lists
//! (#EDE-8's Tier C rule, checked again here): `ede_launch {command}`,
//! `ede_focus {window}`, `ede_close {window}`, `ede_minimize {window}`,
//! `ede_lock`, `ede_logout`, `ede_power {action}`, `ede_select {window}`,
//! `ede_alt_tab_select {window}` (#EDE-65: a hovered Alt-Tab tile),
//! `ede_notify_open {id}`, `ede_notify_close {id, toast?}`, `ede_notify_action
//! {id, key}`, `ede_notify_clear` (an inbox entry's id is `inbox:<id>`),
//! `ede_needs_you_open {id}` (#EDE-65: both hand off to the Exponential app;
//! #EDE-362: an entry of the login's account opens the shell's chat window
//! on its chat, other links go the shell's one way for links; the factory
//! tray button opens the shell's Needs you window, `pages`; this and
//! `ede_install` stay for a person's own document),
//! `ede_tray {service, refresh?}`, `ede_tray_menu {service, id}`, `ede_panel_menu {value}`
//! (#EDE-252: the start button's and the clock's context menus), `ede_open_document
//! {name, page?}` (#EDE-214: Settings on `page`, #EDE-273 `~/settings/<page>`; open popups close),
//! `ede_close_document {name}`, `ede_service {domain, action,
//! args}`, `ede_output {name, mode?, scale?}`, `ede_config {…}`, `ede_settings
//! {page, key, value}` (#EDE-47: the pages `/pages` feeds), `ede_settings_nav
//! {action, module?, query?, target?}` (#EDE-273: System Settings' grid,
//! search and modules, `system_settings.rs`), and the
//! shell model's: `ede_pin {app}` / `ede_unpin {app}`,
//! `ede_taskbar {app}` (Mint's click), `ede_taskbar_scroll {app, direction}`,
//! `ede_previews {app|null}` (the hover previews), `ede_start_menu {open?,
//! query?, category?}`, `ede_chat` (#EDE-239: opens the Assistant, the
//! Exponential app's one window), `ede_workspace {index}`; #EDE-65: `ede_issue
//! {identifier, source, sourceId}` (a start-menu issue, opened in the
//! Exponential app; a Local desktop's issue opens that desktop first); #EXP-2782: no
//! account or team switcher: `/shell/local` {open, name, desktops} is the Local desktop
//! the person opened (none = the login, every team), `ede_connect {action:
//! begin|start|code|open|cancel, instance?}` (Connect Exponential: `/connecting`,
//! `/accounts`; `arcos-shell connect <url>` is the scheme handler's
//! command, forwarding the browser's callback to the running shell);
//! #EDE-57: `ede_share {action: start|run|cancel, name?, account?}` (Share a
//! Local desktop as a team: `/sharing`);
//! #EXP-2024: `/spaces` (the machine's agent spaces) and `ede_space_close
//! {space}` (ends a space, not its session);
//! #EDE-266: `/cuTray` (the taskbar's computer-use status icon and its
//! popup, cu-tray.express: uicore spaces.json `tray` over the holder's
//! `sessions`) and `ede_cu {action, space?}` (select, open, all, pause,
//! resume, takeOver, handBack, stop, close, allow; #EDE-369: full, tile,
//! grid in the Agent spaces window: the compositor's `control_space` and
//! `destroy_space` on the capture loop's connection);
//! #EDE-369: `/agentSpaces` (the Agent spaces window, agent-spaces.express:
//! every space a live tile, one full screen; Super+G `spaces.toggle`);
//! #EDE-267: `/voice` (the holder's Voice tray board: the taskbar's Voice
//! status icon and voice-tray.express) and `ede_voice {action, item?}`
//! (call, mute, end, menu: the holder's `voice-act`; chat: the Assistant).
//! #EDE-315: `/clipboard` (the clipboard manager's history, `clipboard.rs`)
//! and `ede_clipboard {action, id?, value?}` (activate, pin, delete, qr,
//! qr_close, clear, clear_confirm, clear_cancel, scope); Super+V and the
//! taskbar's clipboard button open it. #EDE-314, #AOS-3: `/widgets` (the
//! placed widgets by slot, the open details;
//! `widgets.rs`) and `ede_widgets {action, id}` (move_left, move_right,
//! remove); `/designer` and `ede_designer` (`designer.rs`).
//!
//! `arcos-shell [--windowed] [--popup] [--open <document>] [--exit-after <ms>]`
//!   --windowed    normal windows instead of layer surfaces (macOS, any desktop)
//!   --popup NAME  open a popup document right away (the goldens; `all` = every one)
//!   --open NAME   open an on-demand layer document right away (the goldens)
//!   --exit-after  quit after this many milliseconds (the headless check)
//! `EDE_SHELL_DEMO=1` feeds fixed sample data (apps, windows) instead
//! of the machine's, so a golden never depends on what is installed. Since
//! #EDE-238 the sidebar is never drawn (the start menu's tree is the
//! navigation); the taskbar holds the start button and the `+` (#EDE-355:
//! `ede_launch {new: composer}`; #EDE-361 the shell's own New composer
//! dialog, `composer`; `ede_launch {new: issue}` and the links
//! `exponential://new[-issue]` open it too, on a Local desktop they hand
//! off to the app);
//! `EDE_SHELL_DEMO_TRAY=1` adds the demo's inbox entries and Needs you;
//! `EDE_SHELL_DEMO_KEYBOARD=1|open` two keyboard layouts (#EDE-253: the
//! keyboard applet, `open` with its menu open); the demo's window menu
//! (`--open window-menu`) is the Terminal's.
//! `EDE_SHELL_DEMO_TASKBAR_MENU=<app>` that taskbar group's menu open (#EDE-254).
//! `EDE_SHELL_UPDATING=refresh|upgrade` System Info's updates running (#AOS-60).
//! `EDE_SHELL_DEMO_NO_SOUND=1` no sound server (#EDE-305: the sound applet's disabled state).
//! `EDE_SHELL_DEMO_SPACES=list|window|full` four sample agent spaces (#EXP-2024), the
//! Agent spaces window open (#EDE-369), with the first space full screen.

mod accent;
mod accounts;
mod applets;
mod captures;
mod choose;
mod clipboard;
mod nvml;
mod engine;
mod extensions_page;
mod holder_windows;
mod holder_feeds;
mod assistant_chat;
mod composer;
mod link_router;
mod look;
mod pages;
mod holder_docs;
mod voice_tray;
mod issues;
mod person_only;
mod readings;
mod mail_arc;
mod mailbox;
mod assets;
mod connect;
mod first_run;
mod session_account;
mod control;
mod dbus;
mod desktop_files;
mod desktop_icons;
mod menu_files;
mod mime;
mod device_applet;
mod computer_rows;
mod display_confirm;
mod display_layout;
mod identify;
mod inbox;
mod off_loop;
mod grounds;
mod settings;
mod settings_pages;
mod shortcuts_page;
mod system_settings;
mod share;
mod sealed;
mod spaces;
mod screenshot;
mod sessions_area;
mod start_menu;
mod taskbar_menu;
mod system;
mod thumbs;
mod tray_icon;
mod window_icons;
mod window_menu;
mod slots;
mod computer;
mod designer;
mod widgets;

use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    rc::Rc,
    sync::{mpsc, Arc, Mutex},
    time::{Duration, Instant},
};

use ede_ui::{
    supervise::FrameLine,
    surface::{Layer as DocLayer, SurfaceHeader},
    Change, Document, Runtime,
};
use eui_core::{host::MediaOptions, surface::Layer};
use eui_gpui::host::{ActionEvent, FunctionCallEvent, HostPlugin, InputEvent};
use gpui::App;
use serde_json::{json, Value};
use uicore_data::{apps, clock, Feed};
use uicore_gpui::{LayerShellHost, Surfaces, WindowedHost};
use uicore_model::{layout::shell_layout, reduce, ShellEvent, ShellState, StartMenuApp, TaskbarPress};

struct Options {
    windowed: bool,
    popup: Vec<String>,
    open: Vec<String>,
    /// #VAPP-273: Engine apps whose window opens at start (the goldens).
    open_app: Vec<String>,
    exit_after: Option<u64>,
}

fn parse_args() -> Options {
    let mut o = Options { windowed: false, popup: Vec::new(), open: Vec::new(), open_app: Vec::new(), exit_after: None };
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            // #EDE-56: the exponential:// handler's command: hand the URL to the running shell.
            "connect" => {
                let Some(url) = args.next() else {
                    eprintln!("usage: arcos-shell connect <url>");
                    std::process::exit(2);
                };
                std::process::exit(if connect::forward_url(&url) { 0 } else { 1 });
            }
            "--windowed" => o.windowed = true,
            "--popup" => o.popup.extend(args.next()),
            "--open" => o.open.extend(args.next()),
            "--open-app" => o.open_app.extend(args.next()),
            "--exit-after" => o.exit_after = args.next().and_then(|v| v.parse().ok()),
            "-h" | "--help" => {
                println!("usage: arcos-shell [--windowed] [--popup <document>] [--open <document>] [--open-app <app id>] [--exit-after <ms>] | connect <url>");
                std::process::exit(0);
            }
            other => {
                eprintln!("unknown argument {other:?} (try --help)");
                std::process::exit(2);
            }
        }
    }
    o
}

/// The notifications heard this session, newest first, and (#EDE-65) the
/// signed-in accounts' unread inbox entries ([`inbox`]) merged into them.
#[derive(Default)]
struct Notifications {
    list: Vec<dbus::Notification>,
    /// Ids still showing as toasts.
    toasts: Vec<u32>,
    /// #EDE-65: the inbox entries, newest first.
    inbox: Vec<inbox::InboxItem>,
    /// The inbox entries showing as toasts, until when.
    inbox_toasts: Vec<(String, Instant)>,
    /// Every inbox entry heard, so each toasts once.
    seen: HashSet<String>,
    /// Notification ids dismissed here, until the shape's echo marks them read.
    read_locally: HashSet<String>,
    /// The demo's desktop notifications (the goldens), `(received ms, row)`.
    demo: Vec<(i64, Value)>,
}

/// How long an inbox entry's toast stays (a desktop notification's default).
const INBOX_TOAST: Duration = Duration::from_secs(6);
/// #EDE-302: a focused field's caret, on and off for this long each (the
/// desktop toolkits' ~530 ms).
const CARET_BLINK_MS: u64 = 530;

fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

impl Notifications {
    fn to_json(&self) -> Value {
        let desktop: Vec<(i64, Value)> = if self.demo.is_empty() { self.list.iter().map(|n| (n.received_ms, n.to_json())).collect() } else { self.demo.clone() };
        let toasts: HashSet<u64> = if self.demo.is_empty() { self.toasts.iter().map(|id| *id as u64).collect() } else { [1].into() };
        let mut inbox_toasts: HashSet<String> = self.inbox_toasts.iter().map(|(key, _)| key.clone()).collect();
        if !self.demo.is_empty() {
            // The goldens' toast stack (`--open notifications`): the newest inbox entry too.
            inbox_toasts.extend(self.inbox.first().map(|i| i.key.clone()));
        }
        inbox::merged_feed(&desktop, &toasts, &self.inbox, &inbox_toasts, now_ms())
    }

    fn any_toast(&self) -> bool {
        !self.toasts.is_empty() || !self.inbox_toasts.is_empty()
    }

    /// Expired toasts leave the stack; `true` when one did. Their rows stay
    /// in the bell with their actions, so their ids stay alive: the app hears
    /// NotificationClosed only when the row goes (#EDE-135).
    fn expire(&mut self, now: Instant) -> bool {
        let gone: Vec<u32> = self.list.iter().filter(|n| self.toasts.contains(&n.id) && n.expires_at.is_some_and(|t| now >= t)).map(|n| n.id).collect();
        self.toasts.retain(|id| !gone.contains(id));
        let before = self.inbox_toasts.len();
        self.inbox_toasts.retain(|(_, until)| now < *until);
        !gone.is_empty() || before != self.inbox_toasts.len()
    }

    /// #EDE-65: the inbox as it stands now; what is new since the shell
    /// started toasts (`since_ms`).
    fn set_inbox(&mut self, mut items: Vec<inbox::InboxItem>, since_ms: i64) {
        items.retain(|i| !i.unread_ids.iter().all(|id| self.read_locally.contains(id)));
        items.sort_by(|a, b| b.created_ms.cmp(&a.created_ms));
        let until = Instant::now() + INBOX_TOAST;
        for key in inbox::fresh_items(&items, &mut self.seen, since_ms) {
            self.inbox_toasts.insert(0, (key, until));
        }
        self.inbox_toasts.retain(|(key, _)| items.iter().any(|i| &i.key == key));
        self.inbox = items;
    }

    /// An inbox entry by its feed id.
    fn inbox_item(&self, key: &str) -> Option<inbox::InboxItem> {
        self.inbox.iter().find(|i| i.key == key).cloned()
    }

    /// The entry leaves the bell (marked read here first); the item, to mark read on its server.
    fn inbox_read(&mut self, key: &str) -> Option<inbox::InboxItem> {
        let item = self.inbox_item(key)?;
        self.read_locally.extend(item.unread_ids.iter().cloned());
        self.inbox.retain(|i| i.key != key);
        self.inbox_toasts.retain(|(k, _)| k != key);
        Some(item)
    }

    /// #VAPP-357: an entry whose action failed is unread again, and toasts.
    fn inbox_unread(&mut self, item: inbox::InboxItem) {
        self.read_locally.retain(|id| !item.unread_ids.contains(id));
        if self.inbox_item(&item.key).is_some() {
            return;
        }
        self.inbox_toasts.insert(0, (item.key.clone(), Instant::now() + INBOX_TOAST));
        self.inbox.insert(0, item);
    }

    /// The ids the 100-row cut removed (their NotificationClosed is due).
    fn push(&mut self, n: dbus::Notification) -> Vec<u32> {
        self.list.retain(|x| x.id != n.id);
        self.toasts.retain(|id| *id != n.id);
        self.toasts.insert(0, n.id);
        self.list.insert(0, n);
        let cut: Vec<u32> = self.list.iter().skip(100).map(|x| x.id).collect();
        self.list.truncate(100);
        self.toasts.retain(|id| !cut.contains(id));
        cut
    }

    /// Removes it everywhere; `true` if it was there.
    fn remove(&mut self, id: u32) -> bool {
        let before = self.list.len();
        self.list.retain(|x| x.id != id);
        self.toasts.retain(|x| *x != id);
        before != self.list.len()
    }

    /// #EDE-196: a press on desktop notification `id` as the freedesktop
    /// spec has it. The app hears `ActionInvoked(id, key)`: the pressed
    /// action `key` (only one it offered), or for a press on the
    /// notification itself (`None`) its `default` action when it gave one.
    /// Then the notification closes (`NotificationClosed(id, 2)`, the
    /// person dismissed it), unless the app made it `resident`: then only
    /// its toast goes and the bell keeps it. `true` when anything changed.
    fn invoke(&mut self, dbus: Option<&dbus::Dbus>, id: u32, key: Option<&str>) -> bool {
        let Some(n) = self.list.iter().find(|n| n.id == id) else { return false };
        let action = match key {
            Some(key) => n.has_action(key).then_some(key),
            None => n.has_action(dbus::DEFAULT_ACTION).then_some(dbus::DEFAULT_ACTION),
        };
        if key.is_some() && action.is_none() {
            tracing::warn!(id, key, "a press on an action the notification does not offer");
            return false;
        }
        let resident = n.resident;
        if let (Some(d), Some(action)) = (dbus, action) {
            d.action_invoked(id, action);
        }
        if resident {
            let before = self.toasts.len();
            self.toasts.retain(|x| *x != id);
            return before != self.toasts.len();
        }
        self.remove(id);
        if let Some(d) = dbus {
            d.notification_closed(id, 2);
        }
        true
    }
}

/// What the hosted-popups hook reports: a document's hosted layers.
type HostedReport = (String, Vec<Layer>);

/// #EDE-257: grouped-window-list's hover menu opens only over a button
/// with windows (menus.js HoverMenuController.open: a pinned app without
/// one shows no thumbnails): a `previews.<key>` Popover of a windowless
/// button is never put up (after a holder restart, a hover before its
/// windows were back showed an empty box). Its windows arriving while the
/// pointer stays lay it out again, and the next report opens it. The same
/// for one whose windows are not the ones listed (before its data is in, or
/// after a press on the button ended it).
fn without_windowless_previews(model: &uicore_model::ShellState, layers: Vec<Layer>) -> Vec<Layer> {
    layers
        .into_iter()
        .filter(|l| !(l.hosted && l.kind == "Popover" && l.owner.strip_prefix("previews.").is_some_and(|key| {
            let key = instance_key(key);
            model.taskbar.previews.as_deref() != Some(key.as_str()) || uicore_model::button_windows(model, &key).1.is_empty()
        })))
        .collect()
}

/// A template instance's key from its id segment (eui-core's
/// `instance_segment`: `.` as `~1`, `~` as `~0`).
fn instance_key(segment: &str) -> String {
    segment.replace("~1", ".").replace("~0", "~")
}

/// The last of each surface's hosted-popup reports, in arrival order of
/// those last ones.
/// #EDE-252: the hover previews (`previews…` Popovers) open while a Menu
/// of the same surface is: the ones to close.
fn previews_under_a_menu(layers: &[eui_core::surface::Layer]) -> Vec<String> {
    if !layers.iter().any(|l| l.hosted && l.kind == "Menu") {
        return Vec::new();
    }
    layers.iter().filter(|l| l.hosted && l.kind == "Popover" && l.owner.starts_with("previews")).map(|l| l.owner.clone()).collect()
}

fn latest_reports(reports: impl IntoIterator<Item = HostedReport>) -> Vec<HostedReport> {
    let mut out: Vec<HostedReport> = Vec::new();
    for (document, layers) in reports {
        out.retain(|(d, _)| d != &document);
        out.push((document, layers));
    }
    out
}

/// The shell's state, shared by the host plugin and the main loop.
struct Shell {
    options: Options,
    ui: Arc<Mutex<Runtime>>,
    surfaces: Surfaces,
    /// What every document binds.
    feed: Feed,
    /// The panel button last pressed, and when: its previews stay away.
    previews_pressed: Option<(String, Instant)>,
    /// The shell model (#EDE-50): the taskbar, the start menu, Alt-Tab.
    model: ShellState,
    ede: Option<ede_protocol::Client>,
    /// The installed applications, scanned at start (the launcher, the start menu).
    installed: Vec<apps::App>,
    /// [`Shell::installed`] and (#EXP-2782) the login's published team apps
    /// ([`team_apps_set`]): the launcher's and the start menu's entries.
    apps: Vec<apps::App>,
    menu_apps: Vec<StartMenuApp>,
    /// #EDE-242: what Xwayland says about classes no entry names.
    x11_hints: window_icons::X11Hints,
    /// The compositor's last window list (ede-protocol), to shape `/windows`.
    windows: Vec<ede_protocol::WindowInfo>,
    /// Live thumbnails by window id, refreshed by the capture loop while
    /// the switcher or the previews are open.
    thumbnails: HashMap<String, String>,
    /// #EDE-237: what the Exponential app's windows are (the holder's pages).
    holder_windows: holder_windows::HolderWindows,
    /// #EDE-258: what the start menu navigates (the holder's tree, recents, Assistant).
    holder_feeds: holder_feeds::HolderFeeds,
    /// #EDE-360: the Assistant's chat window (its page, the holder's data, drafts).
    chat: assistant_chat::Chat,
    /// #EDE-360: the page the chat follows (`None` = the window closed).
    chat_watch: mpsc::Sender<Option<String>>,
    /// #EDE-360: a page's data fetched once (a page just shown).
    chat_tx: mpsc::Sender<Value>,
    /// #EDE-360: the composer's literal props as last drawn.
    chat_composer: Value,
    /// #AOS-50: the start menu's places and files, as of its last opening.
    menu_files: Arc<menu_files::Files>,
    /// #EDE-258: the machine's Local desktops with their boards (the tree's Local node).
    local_tree: Vec<uicore_model::StartMenuLocalRow>,
    /// #EXP-2024: THE capture loop's plan and asks (`captures.rs`): the
    /// windows and agent spaces it photographs, derived from what is open.
    captures: Arc<captures::Shared>,
    /// #EXP-2024: the machine's agent spaces, their titles and pictures, the pinned view.
    spaces: spaces::Spaces,
    /// The screen is locked (`session.locked` / `session.unlocked`): nothing is captured.
    locked: bool,
    /// The primary person output's x, y, width, height (#EDE-318: the one
    /// that says `primary`, else the first; a fullscreen window over it covers the view).
    first_output: Option<(i32, i32, i32, i32)>,
    /// #EDE-250: a Display page change waiting for Keep.
    display_confirm: display_confirm::Confirm,
    identify: identify::Identify,
    /// Refused display changes: the page shows the old values again.
    display_refused: u64,
    /// #EDE-313: the Display page's arrangement canvas.
    display_layout: display_layout::Layout,
    /// #EDE-255: since when each urgent button (by its key) asks for
    /// attention (it flashes, shell.json's urgentLit), and a flash tick runs.
    urgent_since: HashMap<String, Instant>,
    flash_ticking: bool,
    /// #EDE-225: every person output's x, y, width, height: the switcher
    /// opens on the one with the focused window.
    person_outputs: Vec<(i32, i32, i32, i32)>,
    /// #EXP-2024: when each layer document last opened (a counter): a later
    /// top layer lies above an earlier one.
    layers_opened: HashMap<String, u64>,
    /// The OSD closes when this passes.
    osd_until: Option<Instant>,
    /// #EDE-253: the window menu open now (or last), from `window.menu`.
    window_menu: Option<ede_protocol::WindowMenu>,
    /// #AOS-34: where the desktop's menu opened, and whether the person's
    /// last copy is files (its Paste).
    desktop_menu: Option<ede_protocol::DesktopMenu>,
    files_copied: bool,
    /// #AOS-26: the desktop's icons, what Desktop settings shows of them, and
    /// how the folder's watch wakes the main loop.
    desktop_icons: desktop_icons::Icons,
    desktop_shown: desktop_icons::Shown,
    desktop_changed: mpsc::Sender<()>,
    /// #AOS-34: the start menu's favourites; `None` = never changed, so
    /// they are the panel's pins.
    favourites: Option<Vec<String>>,
    /// #EDE-89: when each popup document last opened (epoch ms, the clock of
    /// the compositor's event stamps).
    popups_opened: HashMap<String, i64>,
    /// #EDE-168: the height each open taskbar popup was drawn to fit in.
    popup_rooms: HashMap<String, (u32, u32)>,
    /// #AOS-32: where the panel's window buttons are, as last told to the
    /// compositor; `buttons_due` = the panel drew something since.
    window_buttons: Vec<ede_protocol::WindowButton>,
    buttons_due: u8,
    /// Bumped by every fresh Alt+Tab: a delay timer of an earlier one shows nothing.
    switcher_generation: u64,
    notifications: Notifications,
    /// #EDE-65: Needs you across the accounts' teams (the tray button, needs-you.json).
    needs_you: Vec<inbox::NeedsYouItem>,
    /// #EDE-141: the tray's read of the accounts' stores runs off the main
    /// loop, one at a time; a refresh asked for meanwhile runs after it.
    tray_gate: off_loop::Gate,
    /// When the shell started (epoch ms): only inbox entries since then toast.
    started_ms: i64,
    /// `EDE_SHELL_DEMO`: the sample data, nothing leaves the shell.
    demo: bool,
    dbus: Option<dbus::Dbus>,
    tray: Vec<dbus::TrayItem>,
    /// #EDE-56: the Local desktops and the connected accounts' teams.
    workspaces: accounts::Workspaces,
    /// #EDE-56: Connect Exponential's state.
    connect: connect::Connect,
    /// #EDE-303: the first-run wizard's step and what Import found.
    first_run: first_run::Wizard,
    /// #EDE-226: the installs waiting for approval, as the holder tells it.
    installs: session_account::Installs,
    /// #EDE-293: this device as the server sees it (the holder's store).
    device: device_applet::Device,
    /// #EDE-293: the holder's install id, once its file exists.
    device_id: Option<String>,
    /// #EDE-293: a Reconnect not answered by an Online row yet.
    device_pending: device_applet::Pending,
    /// #EXP-2939: whether an ARC is paired here.
    device_arc: device_applet::Arc,
    /// #EDE-226: the account being signed out (Settings' button waits).
    signing_out: Option<String>,
    /// #EDE-226: a sign-out the shell did itself (the account's id).
    /// With it, what stayed on the server.
    signed_out_tx: mpsc::Sender<(String, Option<api::users::Left>)>,
    /// #EDE-57: Share as a team's state.
    share: share::Share,
    /// The Local desktop opened for a share (its store, blobs, identity).
    local: Option<Arc<elocal::LocalDesktop>>,
    /// #EXP-2782: what the Engine runs now (`local:<id>`, `login:<account>`;
    /// none: nothing booted), so a store change re-boots only when it moves.
    engine_on: Option<String>,
    /// #VAPP-273: the login's team apps on the Engine (their windows and widgets).
    engine: Option<engine::SharedEngine>,
    /// #EDE-141: the desktop agent's seats on the running apps: replaced at
    /// every Engine boot, empty after a shutdown.
    engine_seats: engine::exposes::Seats,
    /// #EDE-64: the apps launched in the last seconds.
    launches: system::LaunchGuard,
    /// #EDE-224: the Exponential app's next window after a hand-off.
    focus_next: system::FocusNext,
    /// The installed packages (the factory and the person's directories).
    engine_apps: Vec<engine::EngineApp>,
    /// The login's team apps the Engine does not run: they open in the
    /// Exponential app ([`engine::EngineApp::served`], or refused here).
    holder_apps: Vec<engine::EngineApp>,
    /// #VAPP-273: the login's synced store and its teams' own, while the
    /// Engine runs the login's apps (#EXP-2782: every team's).
    engine_login: Option<engine::synced::Login>,
    /// #EDE-65: the start menu's issue pool (built when the menu opens),
    /// the hits for the current query and the debounce's generation.
    issue_index: Arc<Vec<issues::Indexed>>,
    issue_hits: Vec<uicore_model::StartMenuIssue>,
    issue_search: u64,
    /// #EDE-92: the search's selected result (Up, Down; Enter runs it).
    menu_selection: start_menu::Selection,
    /// #EDE-182: the Date & Time changes timedated is on (a prompt may be
    /// open): the same change again (the zone picker's close re-fires the
    /// zone it just picked) waits for that one instead of asking twice.
    time_changes: Vec<settings_pages::TimeChange>,
    /// #EDE-315: the clipboard manager's history and popup.
    clipboard: clipboard::Manager,
    /// #AOS-3: the placed widgets, the shipped apps some of them are (always
    /// running, whatever desktop is open) and what those read of the computer.
    widgets: widgets::Shared,
    system_engine: Option<engine::SharedEngine>,
    system: Rc<RefCell<readings::System>>,
    /// The mail as the Email extension shows it.
    mailbox: mailbox::Shared,
    /// A colour pick's and a weather fetch's answers, off the main thread.
    picked_tx: mpsc::Sender<widgets::Picked>,
    weather_tx: mpsc::Sender<readings::Fetched>,
    /// #EDE-273: System Settings' place (the grid or a module, the search).
    settings_nav: system_settings::Nav,
    /// #AOS-15: Keyboard › Shortcuts between two writes.
    shortcuts: shortcuts_page::Page,
    /// #AOS-5: Settings › Extensions: the store as last read.
    extensions: extensions_page::Page,
    /// #EDE-359: the holder page an Exponential module of System Settings
    /// draws (the Agents module), and where its documents land.
    holder_doc: holder_docs::Shared,
    holder_doc_tx: mpsc::Sender<holder_docs::Landed>,
    /// #EDE-361: the New composer's holder page (`composer`), the tab its
    /// opener asked for until the page is in, whether the dialog shows and
    /// whether a send closed it.
    composer_doc: holder_docs::Shared,
    /// #AOS-1: the first-run wizard's Computer Use step draws the daemon's
    /// `settings:computer-use`, the document Settings › Computer Use draws.
    wizard_doc: holder_docs::Shared,
    /// #EDE-363: the page windows' holder pages, by window name (an
    /// issue's, a board's; shared with the hosts drawing them).
    page_docs: PageDocs,
    composer_open: Option<Option<String>>,
    composer_shown: bool,
    composer_sent: bool,
    /// Watches while the shell lives (dropping it ends the hot reload).
    _watcher: ede_ui::Watcher,
    _apps_watcher: Option<ede_ui::Watcher>,
}

type SharedShell = Rc<RefCell<Shell>>;

/// Actions from the documents: a press on a popup's anchor opens that
/// popup document; the `ede_*` host functions go to the compositor, the
/// system and the shell model, each only from a document whose header
/// allows it; the hosted popups of the document reach the main loop.
#[derive(Clone)]
struct Host {
    shell: SharedShell,
    document: String,
    /// #EDE-359: the holder page System Settings draws (its own cell: the
    /// leaf is laid out while the shell may be borrowed).
    holder_doc: holder_docs::Shared,
    /// #EDE-361: the New composer's holder page (its own cell, likewise).
    composer_doc: holder_docs::Shared,
    /// #AOS-1: the wizard's Computer Use page (likewise).
    wizard_doc: holder_docs::Shared,
    /// #EDE-363: the page windows' holder pages (likewise).
    page_docs: PageDocs,
    /// #AOS-3: the placed widgets (likewise).
    widgets: widgets::Shared,
    /// The hosted-popups hook fires inside a view update, while the shell
    /// may be borrowed: it reports over its own channel, never through the shell.
    hosted_tx: mpsc::Sender<HostedReport>,
}

/// #EDE-363: the page windows' holder pages, by window name.
type PageDocs = Rc<RefCell<HashMap<String, holder_docs::Shared>>>;

/// Does `document`'s header list `function`? (Tier C: a document grants no
/// privileges; `arcos-ui` refuses such a document already, this is the
/// shell's own check.)
fn allowed(shell: &Shell, document: &str, function: &str) -> bool {
    let ui = shell.ui.lock().unwrap_or_else(|p| p.into_inner());
    // #EDE-363: a page window is its base document.
    let document = pages::base_document(document).unwrap_or(document);
    ui.document(document).is_some_and(|d| d.surface.functions().iter().any(|f| f == function))
}

/// Who calls a host function: a document only what its header lists, the
/// shell itself also for a row it made (an app of the start menu, whose
/// document lists no `ede_launch`).
#[derive(Clone, Copy, Debug, PartialEq)]
enum Caller {
    Document,
    Shell,
}

impl Caller {
    fn may(self, listed: impl FnOnce() -> bool) -> bool {
        self == Caller::Shell || listed()
    }
}

fn with_ede<R>(shell: &SharedShell, f: impl FnOnce(&mut ede_protocol::Client) -> Result<R, ede_protocol::Error>) -> Option<R> {
    let mut s = shell.borrow_mut();
    let Some(ede) = s.ede.as_mut() else {
        tracing::warn!("no ede-protocol connection");
        return None;
    };
    match f(ede) {
        Ok(r) => Some(r),
        Err(e) => {
            tracing::warn!("ede-protocol: {e}");
            None
        }
    }
}

/// #AOS-15: `compositor.toml` was written: the compositor reads it. What it
/// refuses is taken back: the file is `before` again and so is the running
/// config; `Err` = why. A sealed prompt only puts the reload off.
fn config_written(shell: &SharedShell, before: Option<String>) -> Result<(), String> {
    let mut s = shell.borrow_mut();
    let Some(ede) = s.ede.as_mut() else {
        tracing::warn!("no ede-protocol connection");
        return Ok(());
    };
    let why = match ede.call(ede_protocol::Request::ReloadConfig) {
        Ok(_) => return Ok(()),
        Err(e) if e.has_code(ede_protocol::ErrorCode::Conflict) => return Ok(()),
        Err(e) => e.to_string(),
    };
    tracing::warn!("the compositor refused the setting: {why}");
    if let Err(e) = settings::config_restore(before.as_deref()) {
        tracing::warn!("compositor.toml as it was: {e}");
    }
    if let Err(e) = ede.call(ede_protocol::Request::ReloadConfig) {
        tracing::warn!("the config as it was: {e}");
    }
    Err(why)
}

/// #AOS-15: what the shell itself takes from the settings: the clock's
/// hours, and the accent in every surface.
fn settings_taken(shell: &SharedShell, accent: bool, cx: &mut App) {
    clock::set_hours(settings_pages::clock_hours());
    shell.borrow_mut().feed.set("/time", json!(clock::time()));
    if accent {
        let theme = shell_theme(shell.borrow().ui.lock().unwrap_or_else(|p| p.into_inner()).theme());
        shell.borrow_mut().surfaces.set_theme(theme, cx);
    }
}

/// `/pages` and `/config` as they are. `refused` = a control on screen
/// shows what was not taken: a view hears only what moved, so both move
/// (`refused` counts) and it shows the old value again (#AOS-15).
fn settings_reread(shell: &SharedShell, refused: bool, cx: &mut App) {
    static REFUSED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = REFUSED.fetch_add(refused as u64, std::sync::atomic::Ordering::Relaxed) + refused as u64;
    let (mut pages, mut config) = (settings_pages::pages_json(), settings::config_json());
    (pages["refused"], config["refused"]) = (json!(n), json!(n));
    shell.borrow_mut().feed.set("/pages", pages);
    shell.borrow_mut().feed.set("/config", config);
    refresh(shell, cx);
}

/// #AOS-15: Color › Add profile: the file chooser, then the picked file
/// among the person's own profiles.
fn color_profile_add(shell: &SharedShell, cx: &mut App) {
    let window = shell.borrow().surfaces.region(system_settings::DOCUMENT).map(|r| r.handle.into());
    let picked = choose::files(false, window, cx);
    let shell = shell.clone();
    cx.spawn(async move |cx| {
        let from = match picked.await {
            Ok(paths) => paths.into_iter().next(),
            Err(e) => return cx.update(|cx| failed_action(&shell, "open", "the file chooser", &e, cx)),
        };
        let Some(from) = from else { return };
        let added = blocking::unblock(move || {
            let folder = ede_protocol::color::own_folder().ok_or("there is no home folder")?;
            settings_pages::add_color_profile(&from, &folder)
        })
        .await;
        cx.update(|cx| {
            if let Err(e) = &added {
                failed_action(&shell, "add", "the profile", e, cx);
            }
            settings_reread(&shell, false, cx);
        });
    })
    .detach();
}

/// The screens the Color page lists, while it is open.
fn color_screens(shell: &SharedShell, outputs: &[ede_protocol::OutputInfo]) {
    let open = !shell.borrow().demo && shell.borrow().settings_nav.state.module == "color";
    if open {
        settings_pages::set_color_screens(outputs);
        let pages = settings_pages::pages_json();
        shell.borrow_mut().feed.set("/pages", pages);
    }
}

/// #AOS-15: a switch of Applets, or an applet dragged to another place:
/// kept, and the panel drawn with it.
fn applets_set(shell: &SharedShell, args: &Value, cx: &mut App) {
    let arg = |key: &str| args.get(key).and_then(Value::as_str);
    let now = applets::now();
    let next = match (arg("key"), args.get("value").and_then(Value::as_bool)) {
        (Some("move"), _) => now.with_move(arg("id").unwrap_or_default(), arg("before"), arg("after")),
        (Some(id), Some(on)) => now.with_shown(id, on),
        _ => Err("an applet and whether it shows".into()),
    };
    let demo = shell.borrow().demo;
    let kept = next.and_then(|next| if demo { Ok(next) } else { settings::try_persist_shell(next.saved()).map(|()| next) });
    let refused = match kept {
        Ok(next) => {
            applets::set(next);
            apply_change(shell, Change::Applied { name: applets::PANEL.into(), commit: None }, cx);
            false
        }
        Err(e) => {
            failed_action(shell, "save", "the setting", &e, cx);
            true
        }
    };
    settings_reread(shell, refused, cx);
}

/// #AOS-15: `/shortcuts` as the file and the page have it.
fn shortcuts_feed(shell: &SharedShell) {
    let feed = shell.borrow().shortcuts.feed(&settings::read_table());
    shell.borrow_mut().feed.set("/shortcuts", feed);
}

/// #AOS-5: `/extensions`, with the packages in the apps folder as they are now.
fn extensions_feed(shell: &SharedShell, cx: &mut App) {
    if shell.borrow().demo {
        return;
    }
    let feed = shell.borrow().extensions.feed(&app_host::store::all_installed(&engine::apps_dir()));
    shell.borrow_mut().feed.set("/extensions", feed);
    refresh(shell, cx);
}

/// #AOS-5: Settings › Extensions opened, or Try again: the store is read.
fn extensions_open(shell: &SharedShell, cx: &mut App) {
    let read = !shell.borrow().demo && shell.borrow_mut().extensions.open();
    extensions_feed(shell, cx);
    if !read {
        return;
    }
    let shell = shell.clone();
    cx.spawn(async move |cx| {
        let store = blocking::unblock(|| app_host::store::Store::open().map(|store| store.packages)).await;
        cx.update(|cx| {
            shell.borrow_mut().extensions.read(store);
            extensions_feed(&shell, cx);
        });
    })
    .detach();
}

/// #AOS-5: a press on Settings › Extensions. The folder's watcher starts,
/// replaces or stops the app.
fn extensions_press(shell: &SharedShell, key: &str, id: &str, cx: &mut App) {
    if shell.borrow().demo {
        return;
    }
    match key {
        "open" => return extensions_open(shell, cx),
        "install" if shell.borrow_mut().extensions.install(id) => {
            let (shell, id) = (shell.clone(), id.to_string());
            cx.spawn(async move |cx| {
                let wanted = id.clone();
                let done = blocking::unblock(move || app_host::store::Store::open()?.install(&engine::apps_dir(), &wanted)).await;
                cx.update(|cx| {
                    let failed = shell.borrow_mut().extensions.installed(&id, done);
                    if let Some((name, why)) = failed {
                        failed_action(&shell, "install", &name, &why, cx);
                    }
                    extensions_feed(&shell, cx);
                });
            })
            .detach();
        }
        "remove" => shell.borrow_mut().extensions.ask_remove(Some(id)),
        "keep" => shell.borrow_mut().extensions.ask_remove(None),
        "confirm" => {
            let id = shell.borrow_mut().extensions.take_removing();
            if id.as_deref() == Some(mailbox::EMAIL) {
                return email_remove(shell, cx);
            }
            if let Some(Err(why)) = id.map(|id| app_host::store::remove(&engine::apps_dir(), &id)) {
                failed_action(shell, "remove", "the extension", &why, cx);
            }
        }
        _ => return,
    }
    extensions_feed(shell, cx);
}

/// Email goes with its accounts: no sign-in and no mail of it stays here. If
/// one can't be removed (a locked keyring), Email stays too.
fn email_remove(shell: &SharedShell, cx: &mut App) {
    let (shell, accounts) = (shell.clone(), shell.borrow().mailbox.borrow().accounts());
    cx.spawn(async move |cx| {
        let mut done = accounts.as_ref().map(|_| ()).ok_or("Email isn't available right now. Try again in a moment.".to_string());
        for account in accounts.unwrap_or_default() {
            done = done.and(mailbox::ask("remove".into(), json!({"account": account})).await.map(|_| ()));
        }
        let done = done.and_then(|()| app_host::store::remove(&engine::apps_dir(), mailbox::EMAIL));
        cx.update(|cx| {
            if let Err(why) = done {
                failed_action(&shell, "remove", "Email", &why, cx);
            }
            extensions_feed(&shell, cx);
        });
    })
    .detach();
}

/// #AOS-15: a press on Keyboard › Shortcuts, or what the recorded keys did.
fn shortcuts_step(shell: &SharedShell, step: impl FnOnce(&mut shortcuts_page::Page, &toml::Table) -> Result<shortcuts_page::Step, String>, cx: &mut App) {
    use shortcuts_page::Step;
    let before = settings::config_text();
    let done = settings::persist_edit(|table| {
        Ok(match step(&mut shell.borrow_mut().shortcuts, table)? {
            Step::Write(table) => (Some(table), None),
            other => (None, Some(other)),
        })
    });
    let done = match done {
        Ok(None) => config_written(shell, before),
        Ok(Some(Step::Record(key))) => {
            match with_ede(shell, |ede| ede.record_shortcut(true)) {
                Some(id) => {
                    shell.borrow_mut().shortcuts.records(key, id);
                    Ok(())
                }
                None => Err("The keys can't be recorded".into()),
            }
        }
        Ok(Some(Step::StopRecording)) => {
            with_ede(shell, |ede| ede.record_shortcut(false));
            Ok(())
        }
        Ok(Some(_)) => Ok(()),
        Err(e) => Err(e),
    };
    if let Err(e) = done {
        failed_action(shell, "save", "the shortcut", &e, cx);
    }
    shortcuts_feed(shell);
    refresh(shell, cx);
}

fn window_arg(args: &Value) -> Option<ede_protocol::WindowId> {
    args.get("window").and_then(Value::as_str).and_then(|s| ede_protocol::WindowId::new(s).ok())
}

/// Mint's click on the focused window's button: the compositor's minimize
/// (#EDE-48); a `focus` restores it.
/// A launch the person made (the menu, the taskbar, a hotkey; #EDE-76):
/// the compositor's one-shot launch token goes into the app's environment,
/// so its window takes the keyboard. Anything else the shell starts (an
/// Engine app's `launch`, its own tools) opens without it.
fn person_launch(shell: &SharedShell, command: &str) {
    let token = with_ede(shell, |ede| ede.launch_token());
    system::launch_with(command, token.as_deref());
}

/// The desktop entry the menu's `id` was read from.
fn entry_path(id: &str) -> Option<std::path::PathBuf> {
    let file = format!("{}.desktop", id.trim_end_matches(".desktop"));
    apps::data_dirs().into_iter().map(|d| d.join("applications").join(&file)).find(|p| p.is_file())
}

/// #EDE-322 (PR C): the desktop entry the menu's `id` was read from, when
/// it is a system one (the person's own `~/.local/share/applications`
/// overrides it otherwise): the compositor still checks it is root's.
fn system_entry(id: &str) -> Option<String> {
    let found = entry_path(id)?;
    let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
    if home.is_some_and(|h| found.starts_with(h)) {
        return None;
    }
    Some(found.to_string_lossy().into_owned())
}

fn minimize(ede: &mut ede_protocol::Client, id: ede_protocol::WindowId) -> Result<(), ede_protocol::Error> {
    ede.minimize(id)
}

fn document(shell: &Shell, name: &str) -> Option<Document> {
    if let Some(base) = pages::base_document(name) {
        return page_document(shell, name, base);
    }
    let mut doc = shell.ui.lock().unwrap_or_else(|p| p.into_inner()).document(name).cloned()?;
    drawn(&mut doc);
    designed(shell, &mut doc);
    Some(doc)
}

/// #AOS-3: the windows with the designer in them.
fn designed(shell: &Shell, doc: &mut Document) {
    if [first_run::DOCUMENT, system_settings::DOCUMENT].contains(&doc.name.as_str()) {
        if let Some(tree) = shell.ui.lock().unwrap_or_else(|p| p.into_inner()).document(designer::DOCUMENT) {
            designer::graft(doc, tree);
        }
    }
}

/// #EDE-363: a page window: its base document under the page's key, titled
/// after the page, its Skeleton until the page is in.
fn page_document(shell: &Shell, name: &str, base: &str) -> Option<Document> {
    let mut doc = shell.ui.lock().unwrap_or_else(|p| p.into_inner()).document(base).cloned()?;
    doc.name = name.to_string();
    let page = shell.page_docs.borrow().get(name).cloned();
    let (ready, title) = match page {
        Some(page) => {
            let page = page.borrow();
            (page.doc.is_object(), pages::title(name, &page.doc))
        }
        None => (false, pages::title(name, &Value::Null)),
    };
    if let SurfaceHeader::Window { window, .. } = &mut doc.surface {
        window.title = title;
    }
    pages::show(&mut doc, ready);
    Some(doc)
}

/// A document as eDE draws it: the shared sidebar without the IDE's parts
/// (#EDE-65).
fn drawn(doc: &mut Document) {
    if doc.name == "sidebar" {
        uicore_gpui::inline::without(doc, uicore_gpui::inline::EDE_SIDEBAR_PRUNED);
    }
}

impl HostPlugin for Host {
    fn icon(&self, name: &str) -> Option<gpui::SharedString> {
        assets::icon_path(name)
    }

    /// #EDE-65: the glyphs as the IDE paints them (an agent's mark, its
    /// count badge or working dot). #EDE-360: THE sender avatar (the IDE's
    /// `agent_avatar`: the inner glyph on the secondary disc) and a team
    /// agent's own glyph in its colour (`ide:agent:<id>`, the holder's).
    fn icon_element(&self, name: &str, size: f32, color: gpui::Hsla, cx: &App) -> Option<gpui::AnyElement> {
        use gpui::{prelude::*, px};
        if let Some(inner) = name.strip_prefix(domain::chat_document::AVATAR_ICON_PREFIX) {
            // genUI hands an Icon's `size` enum, never its 32 px box: the
            // disc is the IDE's fixed sender size (32 → an 18 px glyph).
            let (disc, glyph) = (SENDER_AVATAR, (SENDER_AVATAR / 2.0 + 2.0).round());
            let inner = self.icon_element(inner, glyph, color, cx).or_else(|| Some(gpui::svg().path(assets::icon_path(inner)?).size(px(glyph)).text_color(color).into_any_element()))?;
            return Some(gpui::div().flex_shrink_0().size(px(disc)).rounded_full().overflow_hidden().flex().items_center().justify_center().bg(gpui::rgba(AVATAR_DISC)).child(inner).into_any_element());
        }
        if name.starts_with("ide:agent:") {
            let glyph = self.shell.try_borrow().ok().and_then(|s| s.chat.glyph(name));
            if let Some((icon, rgb)) = glyph {
                return Some(gpui::svg().path(assets::icon_path(&icon)?).size(px(size)).text_color(gpui::rgb(rgb)).into_any_element());
            }
        }
        uicore_gpui::glyphs::paint(name, size, color, &assets::icon_path, cx)
    }

    /// #EDE-359: System Settings' holder page is a leaf of the window,
    /// drawn by a view of its own (`holder_docs`). #EDE-360: the chat's
    /// paging row (`chat_row_host.page`, its top while older messages
    /// exist): painting it pulls the older ones in, as the IDE's sentinel
    /// does. The tool rows and the Work card come as genUI rows (#EDE-358).
    fn host_leaf_height(&self, component_id: &str, width: f32, window: &mut gpui::Window, cx: &mut App) -> Option<f32> {
        if self.document == assistant_chat::DOCUMENT && component_id == CHAT_PAGE_ROW {
            return Some(CHAT_PAGE_HEIGHT);
        }
        if widgets::is_leaf(component_id) {
            return widgets::leaf_height(&self.widgets, &self.document, component_id, width, window, cx);
        }
        if self.document == composer::DOCUMENT && component_id == composer::LEAF {
            return holder_docs::leaf_height(&self.composer_doc, width, window, cx);
        }
        if self.document == first_run::DOCUMENT && first_run::is_page_leaf(component_id) {
            return holder_docs::leaf_height(&self.wizard_doc, width, window, cx);
        }
        // #EDE-363: a page window's holder page.
        if component_id == pages::LEAF && pages::base_document(&self.document).is_some() {
            let page = self.page_docs.borrow().get(&self.document).cloned()?;
            return holder_docs::leaf_height(&page, width, window, cx);
        }
        if self.document != system_settings::DOCUMENT || component_id != holder_docs::LEAF {
            return None;
        }
        holder_docs::leaf_height(&self.holder_doc, width, window, cx)
    }

    fn host_leaf_width(&self, component_id: &str) -> Option<f32> {
        widgets::leaf_width(&self.widgets, &self.document, component_id)
    }

    fn host_leaf(&self, component_id: &str, window: &mut gpui::Window, cx: &mut App) -> Option<gpui::AnyElement> {
        if self.document == assistant_chat::DOCUMENT && component_id == CHAT_PAGE_ROW {
            use gpui::{prelude::*, px};
            let shell = self.shell.clone();
            cx.defer(move |_| chat_earlier(&shell));
            return Some(gpui::div().h(px(CHAT_PAGE_HEIGHT)).into_any_element());
        }
        if widgets::is_leaf(component_id) {
            return widgets::leaf(&self.shell, &self.widgets, &self.document, component_id, cx);
        }
        if self.document == composer::DOCUMENT && component_id == composer::LEAF {
            return holder_docs::leaf(&self.composer_doc, window, cx);
        }
        if self.document == first_run::DOCUMENT && first_run::is_page_leaf(component_id) {
            return holder_docs::leaf(&self.wizard_doc, window, cx);
        }
        if component_id == pages::LEAF && pages::base_document(&self.document).is_some() {
            let page = self.page_docs.borrow().get(&self.document).cloned()?;
            return holder_docs::leaf(&page, window, cx);
        }
        if self.document != system_settings::DOCUMENT || component_id != holder_docs::LEAF {
            return None;
        }
        holder_docs::leaf(&self.holder_doc, window, cx)
    }

    fn on_action(&self, event: &ActionEvent, cx: &mut App) {
        // #EDE-75: fired by a view the shell updates while it is borrowed: after that borrow.
        if self.shell.try_borrow_mut().is_err() {
            let (host, event) = (self.clone(), event.clone());
            cx.defer(move |cx| host.on_action(&event, cx));
            return;
        }
        tracing::info!(surface = %event.surface_id, component = %event.component_id, name = %event.name, context = %event.context, "action");
        // A Menu's pick: its function with the picked value (window_menu::MENU_PICKS).
        if let Some(args) = window_menu::menu_pick_args(&event.name, &event.context) {
            let call = FunctionCallEvent { surface_id: event.surface_id.clone(), component_id: event.component_id.clone(), name: event.name.clone(), args };
            self.on_function_call(&call, cx);
            return;
        }
        // #EDE-255: the taskbar List's `move` {id, before | after} is an
        // event: its payload reaches the context, the function takes it.
        // #AOS-15: a KeyRecorder sets its own `recording` only beside an event.
        // The applets' List is one of the settings (`ede_settings`).
        if ["ede_taskbar_move", "ede_shortcut", "ede_settings"].contains(&event.name.as_str()) {
            let call = FunctionCallEvent { surface_id: event.surface_id.clone(), component_id: event.component_id.clone(), name: event.name.clone(), args: event.context.clone() };
            self.on_function_call(&call, cx);
            return;
        }
        // The view is mid-update while it dispatches; a popup reads its
        // painted bounds, so that waits for the update to end.
        // #EDE-360: a chat card's Embed bubbles its inner events as
        // {name, context, userMessage?} over the row's {action: card, messageId}.
        if event.name == "ede_chat" && event.context["action"] == "card" && allowed(&self.shell.borrow(), &event.surface_id, "ede_chat") {
            let (shell, context) = (self.shell.clone(), event.context.clone());
            cx.defer(move |_| chat_card(&shell, context));
            return;
        }
        // #EDE-226: the sign-out dialog's answer is an event (a function
        // call there would replace the dialog's own close).
        if event.name == "ede_account" && event.context["action"] == "sign-out" && allowed(&self.shell.borrow(), &event.surface_id, "ede_account") {
            let shell = self.shell.clone();
            cx.defer(move |cx| account_sign_out(&shell, cx));
            return;
        }
        // #EDE-247: a tray item's middle or right button or wheel step
        // (`auxPress {button}`, `scroll {direction}`): an event, its payload
        // reaches the context (never a function's args).
        if event.name == "ede_tray_input" && allowed(&self.shell.borrow(), &event.surface_id, "ede_tray_input") {
            let input = dbus::TrayInput::from_event(event.context["button"].as_str(), event.context["direction"].as_str());
            if let (Some(service), Some(input)) = (event.context["service"].as_str(), input) {
                if let Some(d) = self.shell.borrow().dbus.as_ref() {
                    // On the tray thread (#EDE-135).
                    d.tray_input(service, input);
                }
            }
            return;
        }
        // #EDE-254: a group button's middle button (Box auxPress {button}):
        // grouped-window-list's default closes the last focused window.
        if event.name == "ede_taskbar_input" && allowed(&self.shell.borrow(), &event.surface_id, "ede_taskbar_input") {
            if let (Some(key), Some("middle")) = (button_key(&event.context), event.context["button"].as_str()) {
                let close = uicore_model::taskbar_middle(&self.shell.borrow().model, key);
                if let Some(uicore_model::TaskbarMiddle::Close { id }) = close {
                    if let Ok(id) = ede_protocol::WindowId::new(&id) {
                        with_ede(&self.shell, |ede| ede.close_window(id));
                    }
                }
            }
            return;
        }
        // #EDE-75: the hover previews' change is an event: its {open} reaches
        // a context, never a function's args, and a close ends the thumbnails.
        if event.name == "ede_previews" && allowed(&self.shell.borrow(), &event.surface_id, "ede_previews") {
            let shell = self.shell.clone();
            let app = button_key(&event.context).map(String::from);
            let open = event.context["open"].as_bool().unwrap_or(app.is_some());
            cx.defer(move |cx| previews_changed(&shell, app, open, cx));
            return;
        }
        // A button's menu opened or closed: the model knows, so the next
        // feed of the buttons (a title, a thumbnail) leaves it open.
        if let (true, Some(open)) = (event.name == "ede_taskbar_menu" && allowed(&self.shell.borrow(), &event.surface_id, "ede_taskbar_menu"), event.context["open"].as_bool()) {
            let (shell, key) = (self.shell.clone(), button_key(&event.context).map(String::from));
            cx.defer(move |cx| {
                let current = shell.borrow().model.taskbar.menu.clone();
                if open || current == key {
                    dispatch(&shell, ShellEvent::TaskbarMenu { key: key.filter(|_| open) }, cx);
                    refresh(&shell, cx);
                }
            });
            return;
        }
        let popups = popups_of(&self.shell.borrow(), &event.surface_id, &event.component_id);
        if !popups.is_empty() {
            let shell = self.shell.clone();
            cx.defer(move |cx| {
                for name in &popups {
                    toggle_popup(&shell, name, cx);
                }
            });
        }
    }

    /// The launcher's search box (`/query` filters `/apps`) and the start
    /// menu's (`/shell/startMenu/query`).
    fn on_input(&self, event: &InputEvent, cx: &mut App) {
        let query = event.value.as_str().unwrap_or_default().to_string();
        let shell = self.shell.clone();
        match event.path.as_deref() {
            Some("/query") => cx.defer(move |cx| {
                {
                    let mut s = shell.borrow_mut();
                    let filtered = apps::filter(&s.apps, &query);
                    s.feed.set("/query", json!(query));
                    s.feed.set("/apps", Value::Array(filtered));
                }
                refresh(&shell, cx);
            }),
            Some("/shell/startMenu/query") => cx.defer(move |cx| start_menu_query(&shell, query, cx)),
            // #EDE-315: the clipboard's search.
            Some("/clipboard/query") => cx.defer(move |cx| {
                {
                    let mut s = shell.borrow_mut();
                    let s = &mut *s;
                    s.clipboard.popup.set_query(&s.clipboard.history, &query);
                }
                clipboard_changed(&shell, cx);
            }),
            Some("/designer/query") => cx.defer(move |cx| designer::search(&shell, query, cx)),
            _ => {}
        }
    }

    /// VAPP-281: the document's hosted Popover / Menu layers become popup
    /// windows (the main loop opens and closes them).
    fn on_hosted_popups(&self, layers: &[Layer]) {
        let _ = self.hosted_tx.send((self.document.clone(), layers.to_vec()));
    }

    /// App icons are files in the icon themes; thumbnails are `data:` URLs.
    fn media_options(&self) -> MediaOptions {
        MediaOptions { schemes: Some(vec!["https".into(), "http".into(), "data".into(), "file".into()]), ..Default::default() }
    }

    fn on_function_call(&self, event: &FunctionCallEvent, cx: &mut App) {
        self.call(event, Caller::Document, cx);
    }
}

impl Host {
    fn call(&self, event: &FunctionCallEvent, caller: Caller, cx: &mut App) {
        // #EDE-75: as `on_action`.
        if self.shell.try_borrow_mut().is_err() {
            let (host, event) = (self.clone(), event.clone());
            cx.defer(move |cx| host.call(&event, caller, cx));
            return;
        }
        let (name, args) = (event.name.as_str(), &event.args);
        if !caller.may(|| allowed(&self.shell.borrow(), &event.surface_id, name)) {
            tracing::warn!(document = %event.surface_id, function = name, "refused: not in the document's surface.functions");
            return;
        }
        tracing::info!(document = %event.surface_id, function = name, %args, "host function");
        let shell = self.shell.clone();
        match name {
            "ede_launch" => {
                if args.get("new").and_then(Value::as_str) == Some("composer") {
                    let shell = shell.clone();
                    cx.defer(move |cx| new_composer(&shell, cx));
                } else if args.get("new").and_then(Value::as_str) == Some("issue") {
                    let shell = shell.clone();
                    cx.defer(move |cx| new_issue(&shell, cx));
                } else if let Some(command) = args.get("command").and_then(Value::as_str) {
                    person_launch(&self.shell, command);
                } else if let Some(app) = args.get("app").and_then(Value::as_str) {
                    if app.trim_end_matches(".desktop") == system_settings::APP_ID {
                        // #EDE-273: System Settings is the shell's own window.
                        let s = self.shell.clone();
                        cx.defer(move |cx| settings_show(&s, cx));
                    } else if app.trim_end_matches(".desktop") == HISTORY_APP {
                        // The shell's own Version history (#EDE-53): a document, not a process.
                        let s = self.shell.clone();
                        cx.defer(move |cx| {
                            history_refresh(&s);
                            open_on_demand(&s, "history", cx);
                            refresh(&s, cx);
                        });
                    } else {
                        let (s, app) = (self.shell.clone(), app.to_string());
                        cx.defer(move |cx| launch_or_own(&s, &app, cx));
                    }
                }
                cx.defer(move |cx| {
                    close(&shell, "menu", cx);
                    close(&shell, "start-menu", cx);
                    dispatch(&shell, ShellEvent::StartMenuClose, cx);
                });
            }
            "ede_focus" => {
                if let Some(id) = window_arg(args) {
                    with_ede(&self.shell, |ede| ede.focus(id));
                }
                if event.surface_id == "expo" || event.surface_id == "scale" {
                    let doc = event.surface_id.clone();
                    cx.defer(move |cx| overlay_close(&shell, &doc, cx));
                }
            }
            "ede_history" => {
                match args.get("action").and_then(Value::as_str) {
                    Some("undo") => system::launch("arcos-ui undo"),
                    Some("reset") => system::launch("arcos-ui reset"),
                    other => tracing::warn!(action = ?other, "unknown history action"),
                }
            }
            // #EDE-245: the corner bar, Muffin's toggle_desktop.
            "ede_show_desktop" => {
                with_ede(&self.shell, |ede| ede.toggle_desktop());
            }
            "ede_close" => {
                if let Some(id) = window_arg(args) {
                    with_ede(&self.shell, |ede| ede.close_window(id));
                }
            }
            "ede_minimize" => {
                if let Some(id) = window_arg(args) {
                    with_ede(&self.shell, |ede| minimize(ede, id));
                }
            }
            "ede_lock" => {
                with_ede(&self.shell, |ede| ede.lock());
                cx.defer(move |cx| {
                    close(&shell, "menu", cx);
                    close(&shell, "start-menu", cx);
                });
            }
            // #EDE-305: Log out asks first (Cinnamon's question); its Log out ends the session.
            "ede_logout" => cx.defer(move |cx| logout_ask(&shell, cx)),
            "ede_power" => match args.get("action").and_then(Value::as_str) {
                Some("logout") => {
                    with_ede(&self.shell, |ede| ede.logout());
                }
                Some(action) => power(&shell, action.to_string(), cx),
                None => {}
            },
            "ede_select" => {
                if let Some(id) = window_arg(args) {
                    cx.defer(move |cx| switcher_commit(&shell, Some(id), cx));
                }
            }
            // #EDE-65: the pointer entered a tile (its Box `on.hover`): Mint selects it.
            "ede_alt_tab_select" => {
                if let Some(id) = args.get("window").and_then(Value::as_str).map(String::from) {
                    cx.defer(move |cx| switcher_hover(&shell, &id, cx));
                }
            }
            // #EDE-65: a row's press; an inbox entry hands off to the Exponential app.
            // #EDE-196: a toast's own press too: a desktop notification's default action.
            "ede_notify_open" => {
                if let Some(key) = args.get("id").and_then(Value::as_str).map(String::from) {
                    cx.defer(move |cx| inbox_open(&shell, &key, cx));
                } else if let Some(id) = args.get("id").and_then(Value::as_u64) {
                    cx.defer(move |cx| {
                        notification_invoke(&shell, id as u32, None, cx);
                        close(&shell, "notification-center", cx);
                    });
                }
            }
            "ede_notify_close" => {
                if let Some(key) = args.get("id").and_then(Value::as_str).map(String::from) {
                    // A toast's close only hides it; the bell's marks it read.
                    let toast = args.get("toast").and_then(Value::as_bool).unwrap_or(false);
                    cx.defer(move |cx| if toast { inbox_toast_hide(&shell, &key, cx) } else { inbox_mark_read(&shell, &key, cx) });
                } else if let Some(id) = args.get("id").and_then(Value::as_u64) {
                    cx.defer(move |cx| notification_close(&shell, id as u32, 2, cx));
                }
            }
            "ede_notify_action" => {
                let inbox_key = args.get("id").and_then(Value::as_str).map(String::from);
                let (id, key) = (args.get("id").and_then(Value::as_u64), args.get("key").and_then(Value::as_str).map(String::from));
                if let (Some(inbox_key), Some(key)) = (inbox_key, key.clone()) {
                    cx.defer(move |cx| {
                        if key == "open" {
                            inbox_open(&shell, &inbox_key, cx)
                        } else if let Some(action) = domain::notification_actions::action_index(&key) {
                            inbox_run_action(&shell, &inbox_key, action, cx)
                        } else {
                            inbox_mark_read(&shell, &inbox_key, cx)
                        }
                    });
                } else if let (Some(id), Some(key)) = (id, key) {
                    cx.defer(move |cx| notification_invoke(&shell, id as u32, Some(&key), cx));
                } else {
                    // #EDE-196: a press that names no notification reaches no app (it was silent).
                    tracing::warn!(%args, "a notification action without its notification id or key");
                }
            }
            "ede_notify_clear" => cx.defer(move |cx| notifications_clear(&shell, cx)),
            // #EDE-239: the session area's applet menu and its panel's presses;
            // #EDE-362: All chats, Needs you and Open are the shell's windows, Stop and
            // the answers the holder's over the bus.
            "ede_sessions" => {
                if let Some(press) = sessions_area::press(args) {
                    cx.defer(move |cx| sessions_press(&shell, press, cx));
                }
            }
            "ede_needs_you_open" => {
                if let Some(key) = args.get("id").and_then(Value::as_str).map(String::from) {
                    cx.defer(move |cx| needs_you_open(&shell, &key, cx));
                }
            }
            "ede_tray" => {
                // #EDE-252: `refresh` = the pointer is on an item with a menu:
                // its rows are read again (dbusmenu's AboutToShow) before a
                // press opens them; a press on an item without one activates it.
                if args.get("refresh").and_then(Value::as_bool) == Some(true) {
                    tray_refresh(&shell);
                } else if let Some(service) = args.get("service").and_then(Value::as_str).map(String::from) {
                    cx.defer(move |_| tray_press(&shell, &service));
                }
            }
            "ede_panel_menu" => {
                if let Some(value) = args.get("value").and_then(Value::as_str).map(String::from) {
                    cx.defer(move |cx| panel_menu(&shell, &value, cx));
                }
            }
            // #AOS-34: a pick of the desktop's menu (or its close, `dismiss`).
            "ede_desktop_menu" => {
                if let Some(value) = args.get("value").and_then(Value::as_str).map(String::from) {
                    cx.defer(move |cx| desktop_menu_pick(&shell, &value, cx));
                }
            }
            // #AOS-34: a pick of an app's menu in the start menu.
            "ede_app_menu" => {
                if let (Some(app), Some(value)) = (args.get("app").and_then(Value::as_str).map(String::from), args.get("value").and_then(Value::as_str).map(String::from)) {
                    cx.defer(move |cx| app_menu_pick(&shell, &app, &value, cx));
                }
            }
            // #EDE-253: a pick of the window menu (or its close, `dismiss`).
            "ede_window_menu" => {
                if let Some(value) = args.get("value").and_then(Value::as_str).map(String::from) {
                    cx.defer(move |cx| window_menu_pick(&shell, &value, cx));
                }
            }
            // #EDE-253: the keyboard applet's menu: a layout's index, or `settings`.
            "ede_keyboard_layout" => {
                if let Some(value) = args.get("value").and_then(Value::as_str).map(String::from) {
                    cx.defer(move |cx| keyboard_pick(&shell, &value, cx));
                }
            }
            "ede_open_document" | "ede_close_document" => {
                if let Some(doc) = args.get("name").and_then(Value::as_str).map(String::from) {
                    let open_it = name == "ede_open_document";
                    // #EDE-214: a tray popup's settings link names its page.
                    let page = args.get("page").and_then(Value::as_str).filter(|p| !p.is_empty()).map(String::from);
                    cx.defer(move |cx| {
                        if open_it {
                            // #EDE-214: the popup the link sat in goes, as the menus do.
                            // The borrow ends before the closes (a for loop's head lives through it).
                            let popups = open_popups(&shell.borrow());
                            for popup in popups {
                                close(&shell, &popup, cx);
                            }
                            close(&shell, "menu", cx);
                            close(&shell, "start-menu", cx);
                            dispatch(&shell, ShellEvent::StartMenuClose, cx);
                            match page.as_deref() {
                                Some(page) if doc == "settings" => settings_open_page(&shell, page, cx),
                                None if doc == "settings" => settings_show(&shell, cx),
                                _ => {
                                    open_on_demand(&shell, &doc, cx);
                                    refresh(&shell, cx);
                                }
                            }
                        } else {
                            close(&shell, &doc, cx);
                        }
                    });
                }
            }
            // #EDE-273: System Settings' navigation (a tile, back, the search, Enter).
            "ede_settings_nav" => {
                if let Some(event) = system_settings::event_of(args) {
                    cx.defer(move |cx| settings_step(&shell, event, false, cx));
                }
            }
            // #EDE-359: the window's own controls of the holder page: its
            // header's team Select (`ede_doc {action: team, value}`) and its
            // confirm (`ede_doc {action: dialog, ok, seq}`).
            "ede_doc" => {
                let key = self.holder_doc.borrow().key.clone();
                match (key, args.get("action").and_then(Value::as_str)) {
                    (Some(key), Some("team")) => {
                        if let Some(value) = args.get("value").and_then(Value::as_str) {
                            holder_docs::send_action(key, "ede-team", json!({"value": value}));
                        }
                    }
                    // The page's confirm answered: `{ok, seq}`.
                    (Some(key), Some("dialog")) => {
                        let ok = args.get("ok").and_then(Value::as_bool).unwrap_or(false);
                        holder_docs::send_action(key, "ede-dialog", json!({"ok": ok, "seq": args.get("seq").cloned().unwrap_or(Value::Null)}));
                    }
                    _ => {}
                }
            }
            "ede_service" => {
                let (domain, action) = (args.get("domain").and_then(Value::as_str).map(String::from), args.get("action").and_then(Value::as_str).map(String::from));
                if let (Some(domain), Some(action)) = (domain, action) {
                    // #EDE-316: a person-only domain only from a built-in document.
                    let source = self.shell.borrow().ui.lock().unwrap_or_else(|p| p.into_inner()).document(&event.surface_id).map(|d| d.source.clone());
                    if !person_only::may_call(&event.surface_id, source.as_ref(), &domain, person_only::trusted) {
                        return;
                    }
                    let call_args = args.get("args").cloned().unwrap_or_else(|| json!({}));
                    service_call(&shell, domain, action, call_args, cx);
                }
            }
            "ede_output" => {
                // #EDE-250: a change applies at once and is written only once
                // kept; Revert, or no answer within 15 s, goes back.
                match args.get("action").and_then(Value::as_str) {
                    Some("keep") => {
                        let kept = self.shell.borrow_mut().display_confirm.keep();
                        for (name, setting) in kept {
                            persist_display(&shell, &name, &setting, cx);
                        }
                        // The running config is the file again: a screen that
                        // goes on later comes up as it was kept.
                        with_ede(&self.shell, |ede| ede.call(ede_protocol::Request::ReloadConfig));
                    }
                    Some("revert") => {
                        let back = self.shell.borrow_mut().display_confirm.revert();
                        let _ = apply_display(&self.shell, &back);
                    }
                    // #EDE-318: Make primary applies and is written at once
                    // (nothing to take back: the taskbar moves).
                    _ if args.get("primary").is_some_and(|p| p.as_bool() == Some(true) || p.as_str() == Some("true")) => {
                        if let Some(output) = args.get("name").and_then(Value::as_str) {
                            with_ede(&self.shell, |ede| ede.set_output_with(output, &ede_protocol::OutputSet { primary: Some(true), ..Default::default() }));
                            if let Err(e) = settings::persist_primary(output) {
                                tracing::warn!("compositor.toml: {e}");
                            }
                        }
                    }
                    _ => {
                        if let Some(output) = args.get("name").and_then(Value::as_str).map(String::from) {
                            let mode = args.get("mode").and_then(Value::as_str).map(String::from);
                            let transform = args.get("transform").and_then(Value::as_str).filter(|t| !t.is_empty()).map(String::from);
                            let scale = args.get("scale").and_then(|s| s.as_f64().or_else(|| s.as_str().and_then(|t| t.parse().ok())));
                            let enabled = args.get("enabled").and_then(|e| e.as_bool().or_else(|| e.as_str().and_then(|t| t.parse().ok())));
                            let current = current_output_setting(&self.shell.borrow(), &output);
                            // A Select fires `change` as it opens (the value it has):
                            // no change, no question.
                            let same_mode = mode.is_none() || mode == current.mode;
                            let same_scale = scale.is_none_or(|s| current.scale.is_some_and(|c| (c - s).abs() < 0.001));
                            let same_transform = transform.is_none() || transform == current.transform;
                            if let Some(on) = enabled {
                                if current.enabled != Some(on) {
                                    let changes = display_switch(&self.shell.borrow(), &output, on);
                                    let step = self.shell.borrow_mut().display_confirm.change_many(changes);
                                    display_step(&shell, step, cx);
                                }
                            } else if !(same_mode && same_scale && same_transform) {
                                let step = self.shell.borrow_mut().display_confirm.change(&output, current, display_confirm::OutputSetting { mode, scale, position: None, transform, enabled: None, primary: None });
                                display_step(&shell, step, cx);
                            }
                        }
                    }
                }
                // #EDE-305: Keep and Revert close the question at once (the
                // countdown stopped with them and never wrote it).
                {
                    let mut s = self.shell.borrow_mut();
                    let confirm = s.display_confirm.json();
                    s.feed.set("/display/confirm", confirm);
                }
                cx.defer(move |cx| {
                    outputs_refresh_relayout(&shell, cx);
                    refresh(&shell, cx);
                });
            }
            // #EDE-313: the arrangement canvas (press / move / release /
            // leave) and its Apply / Reset.
            "ede_display" => {
                let point = || Some([args.get("x")?.as_f64()?, args.get("y")?.as_f64()?]);
                let outcome = {
                    let mut s = self.shell.borrow_mut();
                    let l = &mut s.display_layout;
                    match (args.get("event").and_then(Value::as_str), args.get("action").and_then(Value::as_str)) {
                        (Some("press"), _) => point().map_or(display_layout::Outcome::None, |p| l.press(p)),
                        (Some("move"), _) => point().map_or(display_layout::Outcome::None, |p| l.move_to(p)),
                        (Some("release"), _) => l.release(),
                        (Some("leave"), _) => l.leave(),
                        (_, Some("reset")) => {
                            l.reset();
                            display_layout::Outcome::Redraw
                        }
                        (_, Some("select")) => args.get("name").and_then(Value::as_str).map_or(display_layout::Outcome::None, |n| l.select(n)),
                        (_, Some("identify")) => {
                            drop(s);
                            cx.defer(move |cx| identify::show(&shell, cx));
                            return;
                        }
                        (_, Some("nudge")) => {
                            let d = |k: &str| args.get(k).and_then(Value::as_i64).unwrap_or(0) as i32;
                            let edge = args.get("edge").and_then(Value::as_bool).unwrap_or(false);
                            l.nudge(d("dx") * if edge { 1 } else { 10 }, d("dy") * if edge { 1 } else { 10 }, edge)
                        }
                        (_, Some("apply")) => {
                            let changes = l.changes();
                            drop(s);
                            if !changes.is_empty() {
                                let current: Vec<_> = {
                                    let s = self.shell.borrow();
                                    changes.iter().map(|(n, p)| (n.clone(), current_output_setting(&s, n), display_confirm::OutputSetting { position: Some(*p), ..Default::default() })).collect()
                                };
                                let step = self.shell.borrow_mut().display_confirm.change_many(current);
                                display_step(&shell, step, cx);
                            }
                            let shell = shell.clone();
                            cx.defer(move |cx| {
                                outputs_refresh_relayout(&shell, cx);
                                refresh(&shell, cx);
                            });
                            display_layout::Outcome::Redraw
                        }
                        _ => display_layout::Outcome::None,
                    }
                };
                if outcome == display_layout::Outcome::Redraw {
                    let mut s = self.shell.borrow_mut();
                    let v = s.display_layout.json();
                    s.feed.set("/display/layout", v);
                    drop(s);
                    // Deferred: this runs inside the Settings view's own
                    // update, where feeding it again is refused (and the
                    // change would count as pushed).
                    cx.defer(move |cx| refresh(&shell, cx));
                }
            }
            "ede_config" => {
                let before = settings::config_text();
                let refused = settings::persist_config(args).and_then(|()| config_written(&self.shell, before)).err();
                if refused.is_none() && args.get("theme").is_some() {
                    // #EDE-19: apply or remove, as the switch says.
                    system::launch("arcos-theme sync");
                }
                cx.defer(move |cx| {
                    if let Some(e) = &refused {
                        failed_action(&shell, "save", "the setting", e, cx);
                    }
                    // #EDE-250: the scale steps follow "Fractional scaling".
                    outputs_refresh(&shell);
                    settings_reread(&shell, refused.is_some(), cx);
                });
            }
            "ede_tray_menu" => {
                // #EDE-252: a Menu row's value is its dbusmenu id, as a string.
                let id = args.get("id").and_then(|v| v.as_i64().or_else(|| v.as_str().and_then(|s| s.parse().ok())));
                if let (Some(service), Some(id)) = (args.get("service").and_then(Value::as_str), id) {
                    if let Some(d) = self.shell.borrow().dbus.as_ref() {
                        // On the tray thread (#EDE-135).
                        d.tray_menu_event(service, id as i32);
                    }
                }
            }
            // The shell model (#EDE-50).
            // The IDE's rail toggle in the header it shares (#EXP-1725); eDE's
            // sidebar is the rail for good (#EDE-65) and prunes that header.
            "ede_rail" => {}
            "ede_pin" | "ede_unpin" => {
                if let Some(app) = args.get("app").and_then(Value::as_str).map(String::from) {
                    let pin = name == "ede_pin";
                    cx.defer(move |cx| {
                        let app = panel_id(&shell.borrow(), &app);
                        dispatch(&shell, if pin { ShellEvent::TaskbarPin { app } } else { ShellEvent::TaskbarUnpin { app } }, cx);
                        pins_persist(&shell);
                    });
                }
            }
            "ede_taskbar" => {
                if let Some(key) = button_key(args).map(String::from) {
                    cx.defer(move |cx| taskbar_press(&shell, &key, cx));
                }
            }
            "ede_taskbar_scroll" => {
                let (app, direction) = (button_key(args).map(String::from), args.get("direction").and_then(Value::as_str).map(String::from));
                if let (Some(app), Some(direction)) = (app, direction) {
                    let direction = if direction == "up" { uicore_model::ScrollDirection::Up } else { uicore_model::ScrollDirection::Down };
                    if let Some(TaskbarPress::Focus { id }) = uicore_model::taskbar_scroll(&self.shell.borrow().model, &app, direction) {
                        if let Ok(id) = ede_protocol::WindowId::new(&id) {
                            with_ede(&self.shell, |ede| ede.focus(id));
                        }
                    }
                }
            }
            // #EDE-267: the Voice tray's presses: to the holder, Open chat = the Assistant's window.
            "ede_voice" => match voice_tray::press(args) {
                Some(voice_tray::Press::Chat) => cx.defer(move |cx| {
                    close(&shell, voice_tray::POPUP, cx);
                    assistant_open(&shell, cx);
                }),
                Some(voice_tray::Press::Act { action, item }) => voice_tray::act(action, item),
                None => {}
            },
            // #EDE-293: the device applet's Reconnect, #EXP-2939: its rows' switches.
            "ede_device" => {
                match device_applet::press(args) {
                    Some(device_applet::Press::Reconnect) => cx.defer(move |cx| device_reconnect(&shell, cx)),
                    Some(device_applet::Press::Switch { id, on }) => cx.defer(move |cx| computer_switch(&shell, id, on, cx)),
                    None => {}
                }
            }
            // #EDE-266: the computer-use tray's presses (spaces.json `tray`).
            "ede_cu" => {
                if let Some((press, space)) = spaces::tray_press(args) {
                    cx.defer(move |cx| cu_press(&shell, press, space, cx));
                }
            }
            // #EXP-2024: a row's Close ends that space (never its session), on the capture loop's connection.
            "ede_space_close" => {
                if let Some(space) = args.get("space").and_then(Value::as_str) {
                    self.shell.borrow().captures.ask(captures::Ask::Close(space.to_string()));
                }
            }
            "ede_previews" => {
                // A hover Popover's change as a function (a document from before
                // #EDE-75; since #EDE-264 its `open {@path: open}` arrives from the
                // change's payload): the event in `on_action` is the factory's.
                let app = button_key(args).map(String::from);
                let open = args.get("open").and_then(Value::as_bool).unwrap_or(app.is_some());
                cx.defer(move |cx| previews_changed(&shell, app, open, cx));
            }
            // #EDE-47: the settings pages the shell feeds itself (/pages); a compositor.toml key reloads it.
            // #EDE-276: Panel › Group windows by application (grouped-window-list's
            // group-apps), kept in the shell's own file like the pins.
            "ede_settings" if args.get("page").and_then(Value::as_str) == Some("panel") && args.get("key").and_then(Value::as_str) == Some("grouped") => {
                if let Some(grouped) = args.get("value").and_then(Value::as_bool) {
                    cx.defer(move |cx| {
                        dispatch(&shell, ShellEvent::TaskbarGrouped { grouped }, cx);
                        settings::persist_shell(json!({"grouped": grouped}));
                        urgent_flash(&shell, cx);
                    });
                }
            }
            // #AOS-15: Applets: which icons the panel shows, and their order.
            "ede_settings" if args.get("page").and_then(Value::as_str) == Some("applets") => {
                let args = args.clone();
                cx.defer(move |cx| applets_set(&shell, &args, cx));
            }
            // #AOS-15: Color: a profile from a file.
            "ede_settings" if args.get("page").and_then(Value::as_str) == Some("color") && args.get("key").and_then(Value::as_str) == Some("add") => {
                cx.defer(move |cx| color_profile_add(&shell, cx));
            }
            // #AOS-26: Desktop › Icons, kept in the shell's own file.
            "ede_settings" if args.get("page").and_then(Value::as_str) == Some("desktop") => {
                if let (Some(key), Some(on)) = (args.get("key").and_then(Value::as_str).map(String::from), args.get("value").and_then(Value::as_bool)) {
                    cx.defer(move |cx| {
                        let shown = {
                            let mut s = shell.borrow_mut();
                            if !s.desktop_shown.set(&key, on) {
                                return tracing::warn!(key, "no such desktop icon setting");
                            }
                            s.desktop_shown
                        };
                        if !shell.borrow().demo {
                            settings::persist_shell(json!({"desktopIcons": shown.json()}));
                        }
                        desktop_icons::feed(&shell);
                        desktop_icons::follow(&shell, cx);
                        refresh(&shell, cx);
                    });
                }
            }
            // #EXP-2898: Privacy › Computer Use › Exponential: the compositor
            // keeps the answer; Off takes the screen back from every chat.
            "ede_settings" if args.get("page").and_then(Value::as_str) == Some("privacy") && args.get("key").and_then(Value::as_str) == Some("screen") => {
                if let Some(allowed) = args.get("value").and_then(Value::as_bool) {
                    with_ede(&self.shell, |ede| ede.screen_permission(Some(allowed)));
                    cx.defer(move |cx| {
                        shell.borrow_mut().feed.set("/pages", settings_pages::pages_json());
                        refresh(&shell, cx);
                    });
                }
            }
            "ede_settings" if args.get("page").and_then(Value::as_str) == Some(extensions_page::MODULE) => {
                let text = |key: &str| args.get(key).and_then(Value::as_str).unwrap_or_default().to_string();
                let (key, id) = (text("key"), text("value"));
                cx.defer(move |cx| extensions_press(&shell, &key, &id, cx));
            }
            "ede_settings" => {
                let before = settings::config_text();
                let accent = args.get("page").and_then(Value::as_str) == Some("themes");
                // #AOS-15: GTK and Qt apps follow (the theme bridge writes them).
                let apps = args.get("page").and_then(Value::as_str) == Some("accessibility") && matches!(args.get("key").and_then(Value::as_str), Some("high_contrast" | "large_text"));
                match settings_pages::handle(args) {
                Ok(settings_pages::Handled::Applied { reload }) => {
                    let refused = if reload { config_written(&self.shell, before).err() } else { None };
                    if apps && refused.is_none() {
                        system::launch("arcos-theme sync");
                    }
                    cx.defer(move |cx| {
                        if let Some(e) = &refused {
                            failed_action(&shell, "save", "the setting", e, cx);
                        }
                        settings_taken(&shell, accent, cx);
                        settings_reread(&shell, refused.is_some(), cx);
                    });
                }
                Ok(settings_pages::Handled::Unchanged) => {}
                Ok(settings_pages::Handled::Asks(change)) => cx.defer(move |cx| settings_time(&shell, change, cx)),
                // Refused before it was written: the control shows what holds.
                Err(e) => cx.defer(move |cx| {
                    failed_action(&shell, "save", "the setting", &e, cx);
                    settings_reread(&shell, true, cx);
                }),
                }
            }
            "ede_shortcut" => {
                let args = args.clone();
                cx.defer(move |cx| {
                    shortcuts_step(&shell, |page, table| page.press(&args, table), cx);
                    if matches!(args["action"].as_str(), Some("add" | "edit")) {
                        field_focus(&shell, system_settings::DOCUMENT, "sc_dialog_name", cx);
                    }
                });
            }
            // #EDE-57: Share a Local desktop as a team.
            "ede_share" => {
                let args = args.clone();
                cx.defer(move |cx| {
                    match args.get("action").and_then(Value::as_str) {
                        Some("start") => share_start(&shell, cx),
                        Some("run") => share_run(&shell, args.get("name").and_then(Value::as_str).unwrap_or(""), args.get("account").and_then(Value::as_str).unwrap_or("")),
                        Some("cancel") => shell.borrow_mut().share.cancel(),
                        other => tracing::warn!(?other, "unknown share action"),
                    }
                    sharing_changed(&shell, cx);
                });
            }
            // #EDE-226: Approve / Remove on an install waiting in Needs you.
            "ede_install" => {
                let arg = |key: &str| args.get(key).and_then(Value::as_str).unwrap_or("").to_string();
                let (action, id, code) = (arg("action"), arg("id"), arg("code"));
                cx.defer(move |cx| install_press(&shell, &action, id, code, cx));
            }
            // #EDE-303: the first-run wizard's presses.
            "ede_first_run" => {
                let arg = |key: &str| args.get(key).and_then(Value::as_str).unwrap_or("").to_string();
                let (action, item) = (arg("action"), arg("item"));
                let checked = args.get("checked").and_then(Value::as_bool).unwrap_or(false);
                cx.defer(move |cx| first_run_press(&shell, &action, &item, checked, cx));
            }
            // #EDE-56: Connect Exponential.
            "ede_connect" => {
                let args = args.clone();
                cx.defer(move |cx| {
                    let instance = args.get("instance").and_then(Value::as_str).unwrap_or("").to_string();
                    // #EDE-226: one account per login: signed in, Connect is
                    // Settings' Account page; else the Connect window opens.
                    if args.get("action").and_then(Value::as_str) == Some("begin") {
                        if shell.borrow().workspaces.session_account().is_some() {
                            settings_open_page(&shell, "account", cx);
                        } else {
                            close(&shell, "start-menu", cx);
                            close(&shell, "settings", cx);
                            connect_show(&shell, cx);
                            refresh(&shell, cx);
                        }
                        return;
                    }
                    // #EDE-226: exactly one account: a second sign-in never starts.
                    let starts = matches!(args.get("action").and_then(Value::as_str), Some("start" | "code"));
                    if starts && shell.borrow().workspaces.session_account().is_some() {
                        tracing::info!("an account is signed in: no second one");
                        return;
                    }
                    {
                        let mut s = shell.borrow_mut();
                        match args.get("action").and_then(Value::as_str) {
                            Some("start") => s.connect.start(&instance),
                            Some("code") => {
                                let at = if instance.is_empty() { s.connect.instance.clone() } else { instance.clone() };
                                s.connect.start_code(&at)
                            }
                            Some("open") => s.connect.open_page(),
                            Some("cancel") => s.connect.cancel(),
                            other => tracing::warn!(?other, "unknown connect action"),
                        }
                        let feed = s.connect.feed();
                        s.feed.set("/connecting", feed);
                    }
                    // #EDE-226: the browser is what the person looks at now;
                    // Connect comes back with the result (or when opened again).
                    if starts && shell.borrow().connect.in_browser() {
                        close(&shell, "connect", cx);
                    }
                    refresh(&shell, cx);
                });
            }
            // #EDE-255: a button dragged onto another (the List's `move`):
            // the pinned order is persisted like a pin.
            "ede_taskbar_move" => {
                let app = args.get("id").and_then(Value::as_str).map(String::from);
                let (before, after) = (args.get("before").and_then(Value::as_str).map(String::from), args.get("after").and_then(Value::as_str).map(String::from));
                if let Some(app) = app {
                    cx.defer(move |cx| {
                        let pinned = shell.borrow().model.taskbar.pinned.clone();
                        dispatch(&shell, ShellEvent::TaskbarMove { key: app, before, after }, cx);
                        if shell.borrow().model.taskbar.pinned != pinned {
                            pins_persist(&shell);
                        }
                    });
                }
            }
            "ede_taskbar_menu" => {
                let (key, value) = (button_key(args).map(String::from), args.get("value").and_then(Value::as_str).map(String::from));
                if let (Some(key), Some(value)) = (key, value) {
                    // #EDE-276: the pin row pins the button's app.
                    let app = uicore_model::button_windows(&self.shell.borrow().model, &key).0;
                    cx.defer(move |cx| match value.as_str() {
                        // #EDE-252: the menu's "Pinned to the taskbar" checkbox toggles.
                        "pin" if shell.borrow().model.taskbar.pinned.contains(&app) => {
                            dispatch(&shell, ShellEvent::TaskbarUnpin { app }, cx);
                            pins_persist(&shell);
                        }
                        "pin" => {
                            dispatch(&shell, ShellEvent::TaskbarPin { app }, cx);
                            pins_persist(&shell);
                        }
                        "unpin" => {
                            dispatch(&shell, ShellEvent::TaskbarUnpin { app }, cx);
                            pins_persist(&shell);
                        }
                        other => taskbar_menu_pick(&shell, &key, other, cx),
                    });
                }
            }
            "ede_start_menu" => {
                let args = args.clone();
                // #EDE-92: Enter in the search box opens the selected row as a press on it does
                // (after the box's text, which is deferred just before).
                if args.get("activate").and_then(Value::as_bool) == Some(true) {
                    let (host, event) = (self.clone(), event.clone());
                    cx.defer(move |cx| {
                        if let Some(target) = start_menu_activate(&host.shell, cx) {
                            host.start_menu_open(target, &event, cx);
                        }
                    });
                    return;
                }
                // #EDE-258: a press on a row or a place.
                if let Some(id) = args.get("open").and_then(Value::as_str).map(String::from) {
                    let (host, event) = (self.clone(), event.clone());
                    cx.defer(move |cx| {
                        let target = host.shell.borrow().feed.get("/shell").and_then(|v| start_menu::row_target(&v["startMenu"]["nav"], &id));
                        if let Some(target) = target {
                            host.start_menu_open(target, &event, cx);
                        }
                    });
                    return;
                }
                cx.defer(move |cx| {
                    if args.get("toggle").and_then(Value::as_bool) == Some(true) {
                        start_menu_toggle(&shell, cx);
                        return;
                    }
                    if let Some(open) = args.get("open").and_then(Value::as_bool) {
                        dispatch(&shell, if open { ShellEvent::StartMenuOpen } else { ShellEvent::StartMenuClose }, cx);
                    }
                    if let Some(query) = args.get("query").and_then(Value::as_str) {
                        start_menu_query(&shell, query.into(), cx);
                    }
                    if let Some(category) = args.get("category").and_then(Value::as_str) {
                        dispatch(&shell, ShellEvent::StartMenuCategory { category: category.into() }, cx);
                    }
                });
            }
            // #EDE-65: a start-menu issue opens in the Exponential app (until the shell shows issues).
            // #EXP-2782: a Local desktop's issue opens that desktop first; a team's just opens.
            "ede_issue" => {
                if let Some(identifier) = args.get("identifier").and_then(Value::as_str).map(String::from) {
                    let source = issues::issue_source(&args);
                    cx.defer(move |cx| {
                        close(&shell, "start-menu", cx);
                        dispatch(&shell, ShellEvent::StartMenuClose, cx);
                        issue_open(&shell, source, &identifier, cx);
                    });
                }
            }
            // #EDE-360: the taskbar's Assistant (no action): the shell's chat
            // window; the chat document's presses go to its page's holder.
            "ede_chat" if args.get("action").is_none() => cx.defer(move |cx| assistant_open(&shell, cx)),
            "ede_chat" => {
                if let Some(press) = assistant_chat::press(args) {
                    cx.defer(move |cx| chat_press(&shell, press, cx));
                }
            }
            "ede_workspace" => {
                if let Some(index) = args.get("index").and_then(Value::as_u64) {
                    with_ede(&self.shell, |ede| ede.switch_workspace(index as usize));
                }
                if event.surface_id == "expo" {
                    cx.defer(move |cx| overlay_close(&shell, "expo", cx));
                }
            }
            // #EDE-315: the clipboard manager's presses.
            "ede_clipboard" => {
                let args = args.clone();
                cx.defer(move |cx| clipboard_press(&shell, &args, cx));
            }
            "ede_designer" => {
                let (args, document) = (args.clone(), self.document.clone());
                cx.defer(move |cx| designer::press(&shell, &document, &args, cx));
            }
            // #AOS-3: a dock widget's menu, the details' Remove.
            "ede_widgets" => {
                let args = args.clone();
                cx.defer(move |cx| widgets::press(&shell, &args, cx));
            }
            other => tracing::warn!(function = other, "unknown host function"),
        }
    }
}

/// The start menu's own entries (#EDE-53): Files (Nemo, else the default
/// file manager), Version history (the shell's edit history), and the
/// Exponential app when it is installed (it has its own desktop entry).
const FILES_APP: &str = "at.exponential.files";
const HISTORY_APP: &str = "at.exponential.history";

fn builtin_apps(demo: bool) -> Vec<apps::App> {
    let files_exec = if demo || which("nemo") { "nemo".to_string() } else { "xdg-open .".to_string() };
    let files_icon = if demo { None } else { apps::icon_file("system-file-manager").or_else(|| apps::icon_file("folder")) };
    vec![
        apps::App { id: format!("{FILES_APP}.desktop"), name: "Files".into(), comment: "Browse and organize your files".into(), exec: files_exec, exec_url: None, icon: files_icon, concept: None, keywords: "files nemo file manager folders".into(), categories: vec!["Utility".into(), "System".into()], wm_class: None, steam_app: None },
        apps::App { id: format!("{}.desktop", system_settings::APP_ID), name: "System Settings".into(), comment: "Control Center".into(), exec: String::new(), exec_url: None, icon: if demo { None } else { apps::icon_file("preferences-system").or_else(|| apps::icon_file("org.gnome.Settings")) }, concept: None, keywords: "preferences settings control center".into(), categories: vec!["Settings".into(), "System".into()], wm_class: None, steam_app: None },
        apps::App { id: format!("{HISTORY_APP}.desktop"), name: "Version history".into(), comment: "Every edit of the desktop's shell, undo any".into(), exec: String::new(), exec_url: None, icon: None, concept: None, keywords: "version history git undo shell edits".into(), categories: vec!["Utility".into()], wm_class: None, steam_app: None },
    ]
}

fn which(bin: &str) -> bool {
    std::env::var_os("PATH").map(|p| std::env::split_paths(&p).any(|d| d.join(bin).is_file())).unwrap_or(false)
}

/// `/history`: the shell documents' commits, newest first (#EDE-53).
fn history_refresh(shell: &SharedShell) {
    if std::env::var_os("EDE_SHELL_DEMO").is_some_and(|v| !v.is_empty() && v != "0") {
        // The goldens: fixed sample edits instead of the scratch copy's commits.
        let entries = json!([
            {"id": "a1b2c3d4e5f6", "short": "a1b2c3d", "summary": "Edit taskbar.json", "at": "2026-11-06 11:58"},
            {"id": "f6a7b8c9d0e1", "short": "f6a7b8c", "summary": "Edit sidebar.json", "at": "2026-11-06 11:40"},
            {"id": "0f1e2d3c4b5a", "short": "0f1e2d3", "summary": "Factory sidebar.json", "at": "2026-11-06 09:00"}
        ]);
        shell.borrow_mut().feed.set("/history", json!({"entries": entries}));
        return;
    }
    let entries: Vec<Value> = {
        let s = shell.borrow();
        let ui = s.ui.lock().unwrap_or_else(|p| p.into_inner());
        ui.log(60).unwrap_or_default().into_iter().map(|c| json!({"id": c.id, "short": c.id.chars().take(7).collect::<String>(), "summary": c.summary, "at": clock::stamp(c.time)})).collect()
    };
    shell.borrow_mut().feed.set("/history", json!({"entries": entries}));
}

/// A workspace with more windows than this lists them by name in Expo.
const EXPO_PREVIEWS: usize = 4;
/// As much of a title as every overview shows.
const TITLE_START: usize = 24;

/// The titles as the overviews label them, with room for about `room`
/// characters: one that does not fit and starts like another for long keeps
/// its first word and goes on at what tells them apart.
fn told_apart(titles: &[&str], room: usize) -> Vec<String> {
    let common = |a: &str, b: &str| a.chars().zip(b.chars()).take_while(|(x, y)| x == y).count();
    titles
        .iter()
        .enumerate()
        .map(|(i, title)| {
            let same = titles.iter().enumerate().filter(|(j, other)| *j != i && *other != title).map(|(_, other)| common(title, other)).max().unwrap_or(0);
            if same < TITLE_START || title.chars().count() <= room {
                return title.to_string();
            }
            let chars: Vec<char> = title.chars().collect();
            // Back to the start of the word that differs, and the one before.
            let word = |to: usize| chars[..to].iter().rposition(|c| c.is_whitespace() || matches!(c, '/' | '-' | '_')).map_or(0, |p| p + 1);
            let differs = word(same.min(chars.len()));
            let from = if differs > 1 { word(differs - 1) } else { differs };
            let first: String = title.split_whitespace().next().unwrap_or_default().chars().take(TITLE_START / 2).collect();
            if from <= first.chars().count() + 2 {
                return title.to_string();
            }
            format!("{first} … {}", chars[from..].iter().collect::<String>())
        })
        .collect()
}

/// `/expo` and `/scale`: the workspaces with their windows and the active
/// workspace's windows, each with its thumbnail (#EDE-49).
fn overlays_refresh(shell: &SharedShell) {
    let mut s = shell.borrow_mut();
    let thumb = |s: &Shell, id: &str| s.thumbnails.get(id).cloned().unwrap_or_default();
    let workspaces: Vec<Value> = uicore_model::workspace_badges(&s.model)
        .into_iter()
        .map(|b| {
            let windows: Vec<&uicore_model::ShellWindow> = s.model.windows.iter().filter(|w| w.workspace == b.index).collect();
            let titles: Vec<&str> = windows.iter().map(|w| w.title.as_str()).collect();
            let few = windows.len() <= EXPO_PREVIEWS;
            let shown: Vec<Value> = windows.iter().zip(told_apart(&titles, if few { 34 } else { 60 })).map(|(w, label)| json!({"id": w.id, "title": w.title, "label": label, "focused": w.focused, "thumbnail": thumb(&s, &w.id)})).collect();
            // A few windows show their pictures, more of them their names.
            let (previews, rows) = if few { (shown, Vec::new()) } else { (Vec::new(), shown) };
            json!({"index": b.index, "label": format!("Workspace {}", b.index + 1), "active": b.active, "count": b.count, "countText": if b.count == 0 { String::new() } else { b.count.to_string() }, "previews": previews, "rows": rows})
        })
        .collect();
    let active = s.model.workspaces.active;
    let windows: Vec<&uicore_model::ShellWindow> = s.model.windows.iter().filter(|w| w.workspace == active).collect();
    let titles: Vec<&str> = windows.iter().map(|w| w.title.as_str()).collect();
    let scale_windows: Vec<Value> = windows.iter().zip(told_apart(&titles, 34)).map(|(w, label)| json!({"id": w.id, "title": w.title, "label": label, "focused": w.focused, "thumbnail": thumb(&s, &w.id)})).collect();
    s.feed.set("/expo", json!({"workspaces": workspaces}));
    s.feed.set("/scale", json!({"label": format!("Workspace {}", active + 1), "windows": scale_windows}));
}

/// Launches the desktop entry `app` (its id, with or without `.desktop`).
/// #EDE-273: `~/settings/<module>` (a bare id or an old page id too): the
/// start menu's search, an applet's link, the panel menu. The window opens
/// on that module (a Mint tool's module launches the tool instead).
fn settings_open_page(shell: &SharedShell, page: &str, cx: &mut App) {
    close(shell, "start-menu", cx);
    dispatch(shell, ShellEvent::StartMenuClose, cx);
    if page == computer_rows::ARC_WINDOW {
        return arc_show(shell, cx);
    }
    settings_step(shell, uicore_model::settings::SettingsEvent::Link { target: page.to_string() }, true, cx);
}

/// #EXP-2939: the ARC's window (the Exponential app's); while no ARC is
/// connected, or no app is there to open it, the page that connects one.
fn arc_show(shell: &SharedShell, cx: &mut App) {
    if shell.borrow().demo {
        return settings_open_page(shell, computer_rows::ARC, cx);
    }
    let (tx, rx) = flume::bounded(1);
    computer_rows::open_arc(start_menu_token(shell), move |went| {
        let _ = tx.send(went);
    });
    let shell = shell.clone();
    cx.spawn(async move |cx| {
        if let Ok(Err(why)) = rx.recv_async().await {
            tracing::info!("the ARC's window: {why}");
            cx.update(|cx| settings_open_page(&shell, computer_rows::ARC, cx));
        }
    })
    .detach();
}

/// #EDE-273: System Settings comes up where it was (the grid on its first
/// open, and after it was closed); a single instance: an open one comes to
/// the front.
fn settings_show(shell: &SharedShell, cx: &mut App) {
    settings_reap(shell);
    if shell.borrow().surfaces.is_open(system_settings::DOCUMENT) {
        // A single instance: the open window comes to the front. The
        // compositor focuses it (a client's own activation without a token
        // only asks for attention: the taskbar button turned red in the VM).
        let id = shell.borrow().model.windows.iter().find(|w| w.app == system_settings::APP_ID).map(|w| w.id.clone());
        match id.and_then(|id| ede_protocol::WindowId::new(&id).ok()) {
            Some(id) => {
                with_ede(shell, |ede| ede.focus(id));
            }
            None => {
                shell.borrow().surfaces.activate(system_settings::DOCUMENT, cx);
            }
        }
        settings_focus_search(shell, cx);
        return;
    }
    settings_feed(shell);
    // The new window takes the keyboard as it maps (the compositor gives a
    // shell window without a launch token none; the VM showed it behind).
    {
        let mut s = shell.borrow_mut();
        let known: Vec<String> = s.windows.iter().map(|w| w.id.to_string()).collect();
        s.focus_next.arm(&[system_settings::APP_ID], known, Instant::now());
    }
    open_on_demand(shell, system_settings::DOCUMENT, cx);
    let title = shell.borrow().settings_nav.feed()["title"].as_str().unwrap_or_default().to_string();
    shell.borrow().surfaces.set_title(system_settings::DOCUMENT, &title, cx);
    refresh(shell, cx);
    settings_focus_search(shell, cx);
}

/// #EDE-274: on the grid the keyboard is in the search, as cinnamon-settings
/// has it (the window opening, Back, Alt+Left), after the frame that shows it.
fn settings_focus_search(shell: &SharedShell, cx: &mut App) {
    if !shell.borrow().settings_nav.state.module.is_empty() {
        return;
    }
    field_focus(shell, system_settings::DOCUMENT, "search", cx);
}

/// A field that shows from the next layout on: focused once that frame is drawn.
fn field_focus(shell: &SharedShell, document: &'static str, id: &'static str, cx: &mut App) {
    let shell = shell.clone();
    cx.spawn(async move |cx| {
        cx.background_executor().timer(Duration::from_millis(120)).await;
        let _ = cx.update(|cx| shell.borrow().surfaces.focus_component(document, id, cx));
    })
    .detach();
}

/// A settings window the person closed from its frame starts on the grid next time.
fn settings_reap(shell: &SharedShell) {
    let closed = shell.borrow_mut().surfaces.reap_closed();
    // #EDE-360: the chat window closed: its page is no longer followed.
    if closed.iter().any(|n| n == assistant_chat::DOCUMENT) {
        let _ = shell.borrow().chat_watch.send(None);
    }
    if closed.iter().any(|n| n == first_run::DOCUMENT) {
        designer::feed(shell);
    }
    if closed.iter().any(|n| n == system_settings::DOCUMENT) {
        shell.borrow_mut().settings_nav.reset();
        // #EDE-359: a closed window follows no holder page.
        settings_feed(shell);
    }
}

fn settings_feed(shell: &SharedShell) {
    // #AOS-15: a question left open on Keyboard is over with the page.
    if shell.borrow().settings_nav.state.module != "keyboard" {
        shell.borrow_mut().shortcuts = Default::default();
    }
    shortcuts_feed(shell);
    if !shell.borrow().demo {
        // #AOS-15: the mice and touchpads as they are plugged in now.
        if shell.borrow().settings_nav.state.module == "mouse-and-touchpad" {
            settings_pages::set_pointers(with_ede(shell, |ede| ede.pointer_devices()).unwrap_or_default());
            shell.borrow_mut().feed.set("/pages", settings_pages::pages_json());
        }
        let color = shell.borrow().settings_nav.state.module == "color";
        if color {
            let screens = with_ede(shell, |ede| ede.outputs()).unwrap_or_default();
            color_screens(shell, &screens);
        } else {
            settings_pages::set_color_screens(&[]);
        }
        shell.borrow_mut().settings_nav.set_local_ai(genui_local::local::offered(&api::default_data_dir()));
    }
    let feed = shell.borrow().settings_nav.feed();
    shell.borrow_mut().feed.set("/settings", feed);
    // #EDE-359: the open holder module's page is followed (none: dropped).
    let key = shell.borrow().settings_nav.doc_key();
    let (doc, tx) = (shell.borrow().holder_doc.clone(), shell.borrow().holder_doc_tx.clone());
    let fed = {
        let mut doc = doc.borrow_mut();
        doc.follow(key, &tx);
        doc.feed()
    };
    shell.borrow_mut().feed.set("/holderDoc", fed);
}

/// #EDE-359: a holder page's document landed: the page asks to open
/// another (a row's press), a failed write toasts, the window redraws it.
fn holder_doc_landed(shell: &SharedShell, key: &str, doc: Value, cx: &mut App) {
    // #AOS-1: the wizard's Computer Use step and Settings may both follow
    // the daemon's page: each takes the documents of the key it follows.
    // A failed write is toasted once, whichever follows it.
    let wizard = shell.borrow().wizard_doc.clone();
    let mut toasted = false;
    if wizard.borrow().key.as_deref() == Some(key) {
        let asks = wizard.borrow_mut().landed(key, doc.clone());
        // #AOS-4: Models' Local AI row opens Settings beside the wizard.
        if let Some(go) = asks.go {
            settings_open_page(shell, go.trim_start_matches("settings:"), cx);
        }
        if let Some((title, detail)) = asks.toast {
            toast(shell, &title, &detail, cx);
            toasted = true;
        }
        first_run_feed(shell);
        let view = shell.borrow().surfaces.region(first_run::DOCUMENT).map(|r| r.view.clone());
        if let Some(view) = view {
            for leaf in [first_run::AGENT_LEAF, first_run::MODELS_LEAF, first_run::CU_LEAF] {
                uicore_gpui::inline::host_leaf_resized(&view, leaf, cx);
            }
        }
        if shell.borrow().holder_doc.borrow().key.as_deref() != Some(key) {
            refresh(shell, cx);
            return;
        }
    }
    if key == composer::PAGE {
        composer_landed(shell, key, doc, cx);
        return;
    }
    if pages::base_document(key).is_some() {
        page_landed(shell, key, doc, cx);
        return;
    }
    let holder_doc = shell.borrow().holder_doc.clone();
    let asks = holder_doc.borrow_mut().landed(key, doc);
    if let Some((title, detail)) = asks.toast.filter(|_| !toasted) {
        toast(shell, &title, &detail, cx);
    }
    let was = shell.borrow().settings_nav.place();
    if let Some(go) = asks.go {
        shell.borrow_mut().settings_nav.go(&go);
    }
    // #EDE-359: a page opened inside a module starts at its top.
    if shell.borrow().settings_nav.place() != was {
        shell.borrow().surfaces.reveal_top(system_settings::DOCUMENT, "body_scroll", cx);
    }
    settings_feed(shell);
    let fed = holder_doc.borrow().feed();
    shell.borrow_mut().feed.set("/holderDoc", fed);
    let view = shell.borrow().surfaces.region(system_settings::DOCUMENT).map(|r| r.view.clone());
    if let Some(view) = view {
        uicore_gpui::inline::host_leaf_resized(&view, holder_docs::LEAF, cx);
    }
    refresh(shell, cx);
}

/// #EDE-273: one step of the window (a tile, back, the search, Enter, a
/// link): a Mint tool launches; `show` = the window comes up (a link).
fn settings_step(shell: &SharedShell, event: uicore_model::settings::SettingsEvent, show: bool, cx: &mut App) {
    settings_reap(shell);
    let was = shell.borrow().settings_nav.place();
    let next = shell.borrow_mut().settings_nav.step(&event);
    if let Some(command) = next.launch.as_deref() {
        person_launch(shell, command);
    }
    settings_feed(shell);
    if show && next.launch.is_none() {
        settings_show(shell, cx);
    }
    shell.borrow().surfaces.set_title(system_settings::DOCUMENT, &next.title, cx);
    refresh(shell, cx);
    if matches!(event, uicore_model::settings::SettingsEvent::Back) || (show && matches!(event, uicore_model::settings::SettingsEvent::Link { .. })) {
        settings_focus_search(shell, cx);
    }
    // #EDE-359: a module (or its tab, or a page inside it) opens at its
    // top, never at the grid's or the last page's scroll.
    if shell.borrow().settings_nav.place() != was && !shell.borrow().settings_nav.state.module.is_empty() {
        if designer::shown(shell) {
            designer::open(shell, false, cx);
        }
        shell.borrow().surfaces.reveal_top(system_settings::DOCUMENT, "body_scroll", cx);
        if shell.borrow().settings_nav.state.module == extensions_page::MODULE {
            extensions_open(shell, cx);
        }
    }
    // #EDE-301: the jump list scrolls the grid to the picked category's
    // title (All: back to the top), Plasma's persistent orientation.
    if matches!(event, uicore_model::settings::SettingsEvent::Category { .. }) {
        let index = shell.borrow().settings_nav.grid_index();
        let surfaces = &shell.borrow().surfaces;
        match index {
            Some(index) => surfaces.scroll_to_index(system_settings::DOCUMENT, "grid", index as u32, "start", cx),
            None => {
                surfaces.reveal_top(system_settings::DOCUMENT, "body_scroll", cx);
            }
        }
    }
}

/// #EXP-2782: what runs beside the computer's own apps ([`system_follow`]):
/// nothing on an open Local desktop, else the login's published apps of
/// EVERY team (no team is current).
fn engine_target(shell: &SharedShell) -> Option<String> {
    let s = shell.borrow();
    if let Some(open) = &s.model.local.open {
        return Some(format!("local:{open}"));
    }
    Some(format!("login:{}", s.workspaces.session_account()?.id))
}

/// #EXP-2782: the Engine follows [`engine_target`]: a boot only when it
/// moves; on the login the teams' apps come and go beside the running ones.
fn engine_follow(shell: &SharedShell, cx: &mut App) {
    let target = engine_target(shell);
    let running = shell.borrow().engine.is_some();
    let login = target.as_deref().is_some_and(|t| t.starts_with("login:"));
    if target != shell.borrow().engine_on || (login && !running) {
        engine_boot(shell, cx);
    } else if login {
        engine_login_follow(shell, cx);
    }
}

/// #VAPP-273: the apps on the Engine ([`engine_target`]): the login runs its
/// teams' published apps over the synced records as the member
/// (`engine::synced`). Any earlier set goes first; the installed apps run on
/// through every switch ([`system_follow`]).
fn engine_boot(shell: &SharedShell, cx: &mut App) {
    engine_set(shell, cx);
    widgets::follow(shell, cx);
}

fn engine_set(shell: &SharedShell, cx: &mut App) {
    if let Some(engine) = shell.borrow_mut().engine.take() {
        engine::shutdown(&engine, cx);
    }
    // #EDE-141: the desktop agent's seats on those apps go with them (a
    // chat that stays holds none of their stores); the boot below seats the new ones.
    let seats = shell.borrow().engine_seats.clone();
    seats.write().unwrap_or_else(|p| p.into_inner()).clear();
    shell.borrow_mut().engine_login = None;
    let target = engine_target(shell);
    shell.borrow_mut().engine_on = target.clone();
    if target.as_deref().is_some_and(|t| t.starts_with("login:")) {
        engine_login_follow(shell, cx);
        return;
    }
    // The login's team apps leave the start menu with it.
    team_apps_set(shell, &TeamApps::default(), cx);
    if target.is_none() {
        return;
    }
    computer_seats(shell);
}

/// A Local desktop's own agent has the seats of the computer's apps; signed
/// in there is no agent for them (the seats there are the team apps').
fn computer_seats(shell: &SharedShell) {
    if !on_local(shell) {
        return;
    }
    let (seats, eng) = {
        let s = shell.borrow();
        (s.engine_seats.clone(), s.system_engine.clone())
    };
    *seats.write().unwrap_or_else(|p| p.into_inner()) = eng.map(|e| engine::app_seats(&e.borrow())).unwrap_or_default();
}

/// An engine whose apps have the shell's part ([`engine::Desk`]).
fn engine_empty(shell: &SharedShell, cx: &mut App) -> engine::SharedEngine {
    let eng = engine::empty(cx);
    let system = shell.borrow().system.clone();
    eng.borrow_mut().desk = Some(Rc::new(widgets::ShellDesk { shell: shell.clone(), system }));
    eng
}

/// The goldens with widgets (`EDE_SHELL_DEMO_WIDGETS=1`; `new`: a new
/// setup's, none placed yet).
fn demo_widgets() -> bool {
    demo() && std::env::var("EDE_SHELL_DEMO_WIDGETS").is_ok_and(|v| v == "1" || v == "new")
}

/// The store's Email is installed.
fn has_mail(shell: &SharedShell) -> bool {
    shell.borrow().engine_apps.iter().any(|a| a.gets_mail())
}

/// #AOS-3, #AOS-5: the installed apps run signed in or not, whatever desktop
/// is open ([`engine::EngineApp::lasts`]), on an engine of their own over the
/// computer's one store; one that is gone from its folder stops. An app new
/// to that store brings its records from where they were before.
fn system_follow(shell: &SharedShell, cx: &mut App) {
    if !has_mail(shell) {
        mail_arc::stop(&shell.borrow().mailbox);
    }
    let apps: Vec<_> = shell.borrow().engine_apps.iter().filter(|a| a.lasts()).cloned().collect();
    let running = shell.borrow().system_engine.clone();
    if apps.is_empty() && running.is_none() {
        return;
    }
    let stores = match engine::Stores::open(engine::computer_dir()) {
        Ok(stores) => stores,
        Err(e) => return tracing::warn!("the apps of this computer: {e}"),
    };
    let eng = running.unwrap_or_else(|| engine_empty(shell, cx));
    engine::retain(&eng, |running| apps.iter().any(|a| a.key() == running.key()), cx);
    let new: Vec<_> = apps.iter().filter(|a| !eng.borrow().has(a.key())).cloned().collect();
    let earlier = engine::earlier_stores(&shell.borrow().workspaces.desktops, &engine::data_dir());
    engine::take_over(&new, &stores, &earlier);
    engine::add(&eng, apps, &stores, cx);
    let max = engine::window_max(output_size(&shell.borrow()));
    eng.borrow_mut().window_max = max;
    shell.borrow_mut().system_engine = Some(eng);
}

/// #AOS-5: a file came to the apps folder, changed or went (an agent saved a
/// screen): the start menu and the running apps follow.
fn apps_changed(shell: &SharedShell, cx: &mut App) {
    let now = engine::scan_installed(&engine::factory_apps_dir(), &engine::apps_dir());
    let before = std::mem::replace(&mut shell.borrow_mut().engine_apps, now.clone());
    {
        let mut s = shell.borrow_mut();
        s.installed.retain(|entry| !before.iter().any(|a| a.id == entry.id));
        s.installed.extend(now.iter().filter(|a| !a.reads_system()).map(engine::launcher_entry));
    }
    extensions_feed(shell, cx);
    system_follow(shell, cx);
    if !on_local(shell) && shell.borrow().workspaces.session_account().is_some() {
        engine_login_follow(shell, cx);
        return;
    }
    computer_seats(shell);
    team_apps_set(shell, &TeamApps::default(), cx);
    widgets::follow(shell, cx);
}

/// The running set moved: the agent's seats, the window's room.
fn engine_seat(shell: &SharedShell, eng: &engine::SharedEngine) {
    let seats = shell.borrow().engine_seats.clone();
    *seats.write().unwrap_or_else(|p| p.into_inner()) = engine::app_seats(&eng.borrow());
    eng.borrow_mut().window_max = {
        let s = shell.borrow();
        engine::window_max(output_size(&s))
    };
}

/// #EXP-2782: the running apps are the published ones of every team of the
/// login, each over its own team's records, files, grants and role. Nothing
/// while the holder has no store yet (its first delta comes back here).
fn engine_login_follow(shell: &SharedShell, cx: &mut App) {
    // The team apps in a window, and whether it is the active one.
    let open: Vec<(engine::EngineApp, bool)> = {
        let engine = shell.borrow().engine.clone();
        engine.map(|e| e.borrow().running.iter().filter_map(|r| Some((r.app.clone(), r.window?))).collect::<Vec<_>>()).unwrap_or_default()
    }
    .into_iter()
    .map(|(app, window)| (app, window.update(cx, |_, window, _| window.is_window_active()).unwrap_or(false)))
    .collect();
    let apps = engine_login_run(shell, cx);
    widgets::follow(shell, cx);
    team_apps_set(shell, &apps, cx);
    windows_regroup(shell, cx);
    // A new package the shell doesn't run closed its window: as a press on
    // the app; behind another window, a toast alone.
    for (app, active) in open {
        let Some(now) = apps.in_holder.iter().find(|a| a.app.key() == app.key()).map(|a| &a.app) else { continue };
        if active || now.outdated() {
            launch_or_own(shell, app.key(), cx);
        } else {
            failed_action(shell, "reopen", &now.name, "Its new version opens in the Exponential app.", cx);
        }
    }
}

/// #EXP-2782: the start menu lists the login's published team apps (one
/// entry per team; none on a Local desktop) beside the installed ones; an
/// installed package a team publishes is reached through the team's entry,
/// unless the computer has records of its own in it (then both are listed).
fn team_apps_set(shell: &SharedShell, team: &TeamApps, cx: &mut App) {
    {
        let mut s = shell.borrow_mut();
        s.holder_apps = team.in_holder.iter().map(|t| t.app.clone()).collect();
        let team = [team.running.as_slice(), &team.in_holder].concat();
        let here = engine::kept_here(&s.engine_apps);
        let mut all: Vec<apps::App> = s.installed.iter().filter(|a| here.contains(&a.id) || !team.iter().any(|t| t.app.is(&a.id))).cloned().collect();
        all.extend(engine::team_entries(&team, &here));
        all.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
        if all.iter().map(|a| (&a.id, &a.name)).eq(s.apps.iter().map(|a| (&a.id, &a.name))) {
            return;
        }
        s.menu_apps = all.iter().map(apps::App::start_menu_app).collect();
        s.apps = all;
    }
    model_changed(shell, cx);
}

/// The login's published team apps: the Engine's, and those that open in
/// the Exponential app.
#[derive(Default)]
struct TeamApps {
    running: Vec<engine::synced::TeamApp>,
    in_holder: Vec<engine::synced::TeamApp>,
}

/// The login's published team apps (none while the holder has no store yet).
fn engine_login_run(shell: &SharedShell, cx: &mut App) -> TeamApps {
    let (account, store, teams) = {
        let s = shell.borrow();
        let Some(account) = s.workspaces.session_account() else { return TeamApps::default() };
        let Some(store) = s.workspaces.store(&account.id) else {
            tracing::info!("no synced store for the login yet");
            return TeamApps::default();
        };
        (account, store, s.workspaces.login_teams())
    };
    let rows = |shape: &str| sync::shapes::shape_by_name(shape).and_then(|spec| store.read_all(spec).ok()).unwrap_or_default();
    // The ones the shell serves run on its Engine; the others only show in the start menu.
    let (apps, mut in_holder): (Vec<_>, Vec<_>) = engine::synced::login_apps(&rows("apps"), &teams).into_iter().partition(|a| a.app.served());
    // Out of the shell while apps boot: they may borrow it.
    let (login, eng) = {
        let mut s = shell.borrow_mut();
        (s.engine_login.take(), s.engine.take())
    };
    let opened = login.is_none();
    let mut login = match login {
        Some(login) => login,
        None if apps.is_empty() => return TeamApps { running: Vec::new(), in_holder },
        None => {
            let synced = engine::synced::LoginStores::open(&shell.borrow().workspaces, &account);
            match synced {
                Ok(synced) => engine::synced::Login::new(synced, &account.user_id, engine::data_dir().join("teams")),
                Err(e) => {
                    tracing::warn!("the login's records: {e}");
                    in_holder.extend(apps);
                    return TeamApps { running: Vec::new(), in_holder };
                }
            }
        }
    };
    let eng = eng.unwrap_or_else(|| engine_empty(shell, cx));
    eng.borrow_mut().here = engine::kept_here(&shell.borrow().engine_apps);
    login.synced.set_apps(&apps);
    login.synced.feed(&store);
    let people = engine::synced::LoginRows { members: rows("team_members"), teams: rows("teams"), names: Arc::new(engine::synced::user_names(&rows("users"))) };
    if login.follow(&eng, &apps, &people, cx) {
        engine_seat(shell, &eng);
    }
    if opened {
        login.synced.flush();
    }
    let (running, refused): (Vec<_>, Vec<_>) = apps.into_iter().partition(|a| eng.borrow().has(a.app.key()));
    in_holder.extend(refused);
    let mut s = shell.borrow_mut();
    s.engine = Some(eng);
    s.engine_login = Some(login);
    TeamApps { running, in_holder }
}

/// The open Local desktop, else the index's current, opened once
/// (#EDE-57; the index's current is the IDE's too, #EDE-65).
fn local_desktop(shell: &SharedShell) -> Option<Arc<elocal::LocalDesktop>> {
    let current = {
        let s = shell.borrow();
        match &s.model.local.open {
            Some(open) => open.clone(),
            None => s.workspaces.desktops.current()?.to_string(),
        }
    };
    if let Some(open) = shell.borrow().local.clone().filter(|d| d.entry.id == current) {
        return Some(open);
    }
    let opened = match shell.borrow().workspaces.desktops.open_desktop(&current) {
        Ok(d) => Arc::new(d),
        Err(e) => {
            tracing::warn!("local desktop: {e}");
            return None;
        }
    };
    shell.borrow_mut().local = Some(opened.clone());
    Some(opened)
}

/// Share as a team…: the accounts to pick from and what goes up.
fn share_start(shell: &SharedShell, _cx: &mut App) {
    let Some(desktop) = local_desktop(shell) else { return };
    let accounts: Vec<(String, String)> = shell.borrow().workspaces.session_accounts().iter().map(|a| (a.id.clone(), a.email.clone())).collect();
    let summary = share::summary(&desktop);
    shell.borrow_mut().share.start(&desktop.entry.id, accounts, summary);
}

/// The upload, to the picked account, named as asked (else as the desktop).
fn share_run(shell: &SharedShell, name: &str, account: &str) {
    let Some(desktop) = local_desktop(shell) else { return };
    let accounts = shell.borrow().workspaces.session_accounts();
    let Some(account) = accounts.iter().find(|a| a.id == account).or_else(|| accounts.first()).cloned() else {
        shell.borrow_mut().share.state = share::State::NeedsAccount;
        return;
    };
    let name = if name.trim().is_empty() { desktop.entry.name.clone() } else { name.trim().to_string() };
    let client = api::TrpcClient::new(&account.instance_url, shell.borrow().workspaces.auth.token_provider(&account.id));
    // #AOS-1: the desktop is shared under the computer's daemon, the device.
    let device_id = api::device_identity::cli_device_id(&api::default_data_dir());
    let mut s = shell.borrow_mut();
    s.share.account_id = Some(account.id.clone());
    s.share.run(client, desktop, name, Some(device_id));
}

/// `/sharing` into the views.
fn sharing_changed(shell: &SharedShell, cx: &mut App) {
    let feed = shell.borrow().share.feed();
    shell.borrow_mut().feed.set("/sharing", feed);
    refresh(shell, cx);
}

/// The share is done: the desktop becomes the team (its file archived) and
/// the shell goes back to the login (#EXP-2782: the team is one of its teams).
fn share_done(shell: &SharedShell, shared: elocal::share::Shared, cx: &mut App) {
    let (desktop_id, account) = {
        let s = shell.borrow();
        (s.share.desktop_id.clone(), s.share.account_id.clone())
    };
    if let (Some(desktop_id), Some(account)) = (desktop_id, account) {
        let shared_as = elocal::SharedAs { account, team_id: shared.team_id.clone(), slug: shared.slug.clone(), shared_at: elocal::time::now() };
        let archived = shell.borrow_mut().workspaces.desktops.archive(&desktop_id, Some(shared_as));
        if let Err(e) = archived {
            tracing::warn!("archive: {e}");
        }
        shell.borrow_mut().local = None;
    }
    tracing::info!(team = %shared.team_id, "shared as a team");
    local_refresh(shell, cx);
}

/// #EDE-223: `accounts.json` moved under the shell (the app or the CLI signed
/// in or out): the account's sync starts or stops, Settings' Account page
/// follows; #EXP-2782: a sign-in goes to the login (every team, none
/// current), a sign-out on the login opens the current Local desktop.
fn account_changed(shell: &SharedShell, event: api::AuthEvent, cx: &mut App) {
    tracing::info!(?event, "accounts.json changed");
    match &event {
        api::AuthEvent::SignedIn { account_id } => {
            // #EDE-226: exactly one account per login: another one's sign-in changes nothing here.
            let account = shell.borrow().workspaces.session_account().filter(|a| &a.id == account_id);
            if account.is_none() {
                return;
            }
            if let Some(account) = account {
                shell.borrow().workspaces.start_account(&account);
            }
            local_refresh(shell, cx);
            if on_local(shell) {
                local_close(shell, cx);
            }
        }
        api::AuthEvent::SignedOut { account_id } | api::AuthEvent::Unauthorized { account_id } => {
            shell.borrow().workspaces.stop_account(account_id);
            // #EDE-226: a deliberate sign-out leaves no store behind.
            shell.borrow().workspaces.wipe_when_forgotten(account_id);
            if shell.borrow().signing_out.as_ref() == Some(account_id) {
                shell.borrow_mut().signing_out = None;
            }
            connect_reset(shell);
            local_refresh(shell, cx);
        }
    }
    accounts_feed(shell);
    installs_follow(shell, cx);
    // #EDE-303: the wizard's Connect step follows the sign-in.
    first_run_feed(shell);
}

/// `/accounts` (one at most) and whether its sign-out runs.
fn accounts_feed(shell: &SharedShell) {
    let (accounts, busy) = {
        let s = shell.borrow();
        (s.workspaces.accounts_json(), s.signing_out.is_some())
    };
    let mut s = shell.borrow_mut();
    s.feed.set("/accounts", accounts);
    s.feed.set("/account", json!({"signingOut": busy}));
}

/// #EDE-305: the tallest a dialog (Connect, Log out) grows to (its content hugs it).
const CONNECT_MAX_HEIGHT: f32 = 640.0;

/// #EDE-226: the account left: Connect starts over.
fn connect_reset(shell: &SharedShell) {
    let mut s = shell.borrow_mut();
    if matches!(s.connect.state, connect::State::Done { .. }) {
        s.connect.cancel();
        let feed = s.connect.feed();
        s.feed.set("/connecting", feed);
    }
}

/// #EDE-305: Connect Exponential is a dialog window (its frame, the taskbar,
/// under other windows when they take the focus; Escape and × close it):
/// asked again it comes to the front; a new one takes the keyboard as it
/// maps (the compositor gives a shell window without a launch token none).
fn connect_show(shell: &SharedShell, cx: &mut App) {
    settings_reap(shell);
    let opens = !shell.borrow().surfaces.is_open(connect::DOCUMENT);
    dialog_show(shell, connect::DOCUMENT, connect::APP_ID, cx);
    if opens {
        field_focus(shell, connect::DOCUMENT, "connect_instance", cx);
    }
}

/// A dialog window of the shell (`Surfaces::set_dialogs`) on screen: the
/// open one comes to the front, a new one takes the keyboard as it maps.
fn dialog_show(shell: &SharedShell, document: &str, app_id: &str, cx: &mut App) {
    settings_reap(shell);
    if shell.borrow().surfaces.is_open(document) {
        let id = shell.borrow().model.windows.iter().find(|w| w.app == app_id).map(|w| w.id.clone());
        match id.and_then(|id| ede_protocol::WindowId::new(&id).ok()) {
            Some(id) => {
                with_ede(shell, |ede| ede.focus(id));
            }
            None => {
                shell.borrow().surfaces.activate(document, cx);
            }
        }
        return;
    }
    {
        let mut s = shell.borrow_mut();
        let known: Vec<String> = s.windows.iter().map(|w| w.id.to_string()).collect();
        s.focus_next.arm(&[app_id], known, Instant::now());
    }
    open_on_demand(shell, document, cx);
}

/// #EDE-303: the first-run wizard on screen (a dialog window); a new one
/// starts at Welcome and looks for the other desktops' settings off the
/// main thread (the goldens: the sample, at `EDE_SHELL_FIRST_RUN_STEP`).
fn first_run_show(shell: &SharedShell, cx: &mut App) {
    if !shell.borrow().surfaces.is_open(first_run::DOCUMENT) {
        // A closed one's draft goes.
        designer::feed(shell);
        if shell.borrow().demo {
            let mut s = shell.borrow_mut();
            s.first_run.start(first_run::demo_desktops());
            if let Some(step) = std::env::var("EDE_SHELL_FIRST_RUN_STEP").ok().as_deref().and_then(first_run::Step::parse) {
                while s.first_run.step != step && s.first_run.step != first_run::Step::Done {
                    s.first_run.next();
                }
            }
        } else {
            shell.borrow_mut().first_run.start(Vec::new());
            first_run_scan(shell, cx);
        }
    }
    shell.borrow_mut().feed.set("/config", settings::config_json());
    // Its Computer Use step reads the screen permission as it is now.
    shell.borrow_mut().feed.set("/pages", settings_pages::pages_json());
    first_run_feed(shell);
    dialog_show(shell, first_run::DOCUMENT, first_run::APP_ID, cx);
    first_run_designer(shell, cx);
    refresh(shell, cx);
}

/// #AOS-3: the wizard came to its Desktop step.
fn first_run_designer(shell: &SharedShell, cx: &mut App) {
    if shell.borrow().first_run.step == first_run::Step::Desktop {
        designer::open(shell, true, cx);
    }
}

/// `/firstRun` from the wizard.
fn first_run_feed(shell: &SharedShell) {
    let mut s = shell.borrow_mut();
    let mut feed = s.first_run.feed();
    // #AOS-1: the daemon's page unanswered: the step says so.
    feed["pageUnavailable"] = s.wizard_doc.borrow().feed()["unavailable"].clone();
    s.feed.set("/firstRun", feed);
    // #AOS-1/#AOS-2: the Agent and Computer Use steps follow the daemon's
    // page while they show.
    let key = first_run::step_page(s.first_run.step).map(str::to_string);
    let (doc, tx) = (s.wizard_doc.clone(), s.holder_doc_tx.clone());
    doc.borrow_mut().follow(key, &tx);
}

/// #EDE-303: the installed desktops' settings, read (never written) on a
/// background thread; they reach Import while the wizard is still open.
fn first_run_scan(shell: &SharedShell, cx: &mut App) {
    let (apps, connected): (Vec<(String, String)>, Vec<String>) = {
        let s = shell.borrow();
        let apps = s.menu_apps.iter().map(|a| (a.id.clone(), a.name.clone())).collect();
        let connected = s.feed.get("/outputs").and_then(Value::as_array).into_iter().flatten().filter_map(|o| o["name"].as_str().map(String::from)).collect();
        (apps, connected)
    };
    let shell = shell.clone();
    cx.spawn(async move |cx| {
        let found = cx
            .background_executor()
            .spawn(async move {
                let layouts = settings_pages::xkb_layouts();
                let app_name = |id: &str| apps.iter().find(|(a, _)| a == id).map(|(_, n)| n.clone());
                let layout_name = |code: &str| layouts.iter().find(|l| l["value"].as_str() == Some(code)).and_then(|l| l["label"].as_str().map(String::from));
                let src = first_run::Sources {
                    config_home: settings_pages::config_home(),
                    data_home: settings_pages::data_home(),
                    data_dirs: settings_pages::data_dirs(),
                    gsettings: &settings_pages::gsettings_get,
                    app_name: &app_name,
                    layout_name: &layout_name,
                    connected,
                };
                first_run::scan(&src)
            })
            .await;
        tracing::info!(desktops = ?found.iter().map(|d| d.id).collect::<Vec<_>>(), "first run: the installed desktops");
        let _ = cx.update(|cx| {
            let open = shell.borrow().surfaces.is_open(first_run::DOCUMENT);
            if open && shell.borrow_mut().first_run.found(found) {
                first_run_feed(&shell);
                refresh(&shell, cx);
            }
        });
    })
    .detach();
}

/// #EDE-303: a press in the wizard (`ede_first_run {action}`).
fn first_run_press(shell: &SharedShell, action: &str, item: &str, checked: bool, cx: &mut App) {
    match action {
        "open" => return first_run_show(shell, cx),
        "next" => {
            if shell.borrow().first_run.step == first_run::Step::Desktop {
                designer::commit(shell, cx);
            }
            let take = shell.borrow_mut().first_run.next();
            if !take.is_empty() && !shell.borrow().demo {
                first_run_take(shell, take, cx);
            }
        }
        // Inside the designer first.
        "back" if shell.borrow().first_run.step == first_run::Step::Desktop && designer::back(shell, cx) => return,
        "back" => shell.borrow_mut().first_run.back(),
        "toggle" => shell.borrow_mut().first_run.toggle(item, checked),
        "finish" => {
            let (doc, tx) = (shell.borrow().wizard_doc.clone(), shell.borrow().holder_doc_tx.clone());
            doc.borrow_mut().follow(None, &tx);
            return close(shell, first_run::DOCUMENT, cx);
        }
        other => tracing::warn!(other, "unknown first-run action"),
    }
    first_run_designer(shell, cx);
    first_run_feed(shell);
    refresh(shell, cx);
}

/// One of Import's picks in `compositor.toml`; one the compositor refuses is not kept.
fn config_take(shell: &SharedShell, accent: bool, write: impl FnOnce() -> Result<(), String>, cx: &mut App) {
    let before = settings::config_text();
    let refused = write().and_then(|()| config_written(shell, before)).err();
    if let Some(e) = &refused {
        failed_action(shell, "save", "the setting", e, cx);
    }
    settings_taken(shell, accent, cx);
    settings_reread(shell, refused.is_some(), cx);
}

/// #EDE-303: Import's picks into eDE's own settings, the way Settings
/// writes them: the pins, `[keyboard]`, the outputs (through Keep / Revert).
fn first_run_take(shell: &SharedShell, take: Vec<first_run::Found>, cx: &mut App) {
    for found in take {
        match found {
            first_run::Found::Apps(apps) => {
                for app in apps {
                    let app = panel_id(&shell.borrow(), &app);
                    dispatch(shell, ShellEvent::TaskbarPin { app }, cx);
                }
                pins_persist(shell);
            }
            first_run::Found::Keyboard { layout, variant } => config_take(shell, false, || settings::persist_config(&json!({"keyboard": {"layout": layout, "variant": variant}})), cx),
            first_run::Found::Clock(hours) => config_take(shell, false, || settings_pages::handle(&json!({"page": "datetime", "key": "clock", "value": hours.to_string()})).map(drop), cx),
            first_run::Found::Accent(accent) => config_take(shell, true, || settings_pages::handle(&json!({"page": "themes", "key": "accent", "value": accent})).map(drop), cx),
            first_run::Found::Pointer { mouse, touchpad } => config_take(shell, false, || settings::persist_edit(|t| Ok((Some(first_run::with_pointers(t, &mouse, &touchpad)?), ()))), cx),
            first_run::Found::Shortcuts(list) => {
                config_take(shell, false, || settings::persist_edit(|t| Ok((Some(shortcuts_page::with_customs(t, list)), ()))), cx);
                shortcuts_feed(shell);
            }
            first_run::Found::Display(monitors) => {
                let outputs = shell.borrow().feed.get("/outputs").and_then(Value::as_array).cloned().unwrap_or_default();
                let changes: Vec<_> = {
                    let s = shell.borrow();
                    first_run::display_changes(&monitors, &outputs).into_iter().map(|(name, wanted)| (name.clone(), current_output_setting(&s, &name), wanted)).collect()
                };
                if !changes.is_empty() {
                    let step = shell.borrow_mut().display_confirm.change_many(changes);
                    display_step(shell, step, cx);
                }
                if let Some(primary) = monitors.iter().find(|m| m.primary).filter(|m| outputs.iter().any(|o| o["name"].as_str() == Some(m.connector.as_str()))) {
                    with_ede(shell, |ede| ede.set_output_with(&primary.connector, &ede_protocol::OutputSet { primary: Some(true), ..Default::default() }));
                    if let Err(e) = settings::persist_primary(&primary.connector) {
                        tracing::warn!("compositor.toml: {e}");
                    }
                }
                outputs_refresh_relayout(shell, cx);
            }
        }
    }
}

/// #EDE-305: the Log out question, a dialog window over the windows (the
/// start menu that asked closes).
fn logout_ask(shell: &SharedShell, cx: &mut App) {
    close(shell, "start-menu", cx);
    dispatch(shell, ShellEvent::StartMenuClose, cx);
    dialog_show(shell, LOGOUT_DOCUMENT, LOGOUT_APP_ID, cx);
}

/// #EDE-305: the Log out question's document and its window's app id.
const LOGOUT_DOCUMENT: &str = "logout";
const LOGOUT_APP_ID: &str = "at.exponential.logout";

/// #EDE-226: Connect with the sign-in's result, still on the instance it was for.
fn connect_reopen(shell: &SharedShell, cx: &mut App) {
    if shell.borrow().surfaces.is_open("connect") {
        return;
    }
    let instance = shell.borrow().connect.instance.clone();
    shell.borrow_mut().feed.set("/connect", json!({"instance": instance}));
    connect_show(shell, cx);
    refresh(shell, cx);
    // The person's to edit from here.
    shell.borrow_mut().feed.remove("/connect");
}

/// #EDE-226: Sign out of Exponential, the holder's to do; the shell does it
/// when no holder takes it ([`session_account::sign_out`]).
fn account_sign_out(shell: &SharedShell, cx: &mut App) {
    let account = shell.borrow().workspaces.session_account();
    let Some(account) = account.filter(|_| shell.borrow().signing_out.is_none() && !shell.borrow().demo) else { return };
    shell.borrow_mut().signing_out = Some(account.id.clone());
    accounts_feed(shell);
    refresh(shell, cx);
    let asked = accounts::holder_command(api::holder::Command::SignOut { account: account.id.clone() });
    let (auth, done) = (shell.borrow().workspaces.auth.clone(), shell.borrow().signed_out_tx.clone());
    let spawned = std::thread::Builder::new().name("ede-shell-sign-out".into()).spawn(move || {
        if let Some(left) = session_account::sign_out(&auth, &api::default_data_dir(), &account, asked) {
            let _ = done.send((account.id, left));
        }
    });
    if let Err(e) = spawned {
        shell.borrow_mut().signing_out = None;
        accounts_feed(shell);
        failed_action(shell, "sign out of", "Exponential", &e.to_string(), cx);
    }
}

/// #EDE-226: the press goes to the holder, with the code the person compared.
fn install_press(shell: &SharedShell, action: &str, install: String, code: String, cx: &mut App) {
    let account = shell.borrow().workspaces.session_account().map(|a| a.id);
    let Some(account) = account.filter(|_| !shell.borrow().demo) else { return };
    let command = match action {
        "approve" => api::holder::Command::Approve { account, install, code },
        "remove" => api::holder::Command::Remove { account, install, code },
        other => return tracing::warn!(action = other, "unknown install action"),
    };
    if !accounts::holder_command(command) {
        failed_action(shell, action, "the install", "The Exponential app is not running", cx);
    }
}

/// #EDE-226: `/installs` as the holder's file has it now, a failed press told once.
fn installs_follow(shell: &SharedShell, cx: &mut App) {
    if shell.borrow().demo {
        return;
    }
    let (changed, failed) = {
        let mut s = shell.borrow_mut();
        let account = s.workspaces.session_account().map(|a| a.id);
        let changed = s.installs.follow(&api::default_data_dir(), account.as_deref());
        (changed, s.installs.failed())
    };
    if changed {
        {
            let mut s = shell.borrow_mut();
            let installs = s.installs.feed();
            s.feed.set("/installs", installs);
            let needs = needs_feed(&s);
            s.feed.set("/needsYou", needs);
        }
        refresh(shell, cx);
    }
    if let Some((verb, message)) = failed {
        failed_action(shell, &verb, "the install", &message, cx);
    }
}

/// #EDE-293: `/device`, this device's connection as the server sees it:
/// its row in the session account's store (the holder's), read again each
/// second since an unchanged row still ages out of the online window.
/// `true` when the feed changed.
fn device_follow(shell: &SharedShell) -> bool {
    let now = now_ms();
    let mut s = shell.borrow_mut();
    if s.demo {
        s.device = device_applet::demo(now);
    } else {
        if s.device_id.is_none() {
            // #AOS-1: the computer's daemon is the device (its id file, read
            // only: the shell never mints one).
            s.device_id = std::fs::read_to_string(api::default_data_dir().join("cli-device-id")).ok().map(|id| id.trim().to_string()).filter(|id| !id.is_empty());
        }
        let account = s.workspaces.session_account();
        let device = match (account, s.device_id.as_deref()) {
            (Some(account), Some(id)) => s.workspaces.store(&account.id).and_then(|store| device_applet::read(&store, id)).unwrap_or_default(),
            _ => Default::default(),
        };
        s.device = device;
    }
    let online = s.device.online(now);
    let pending = s.device_pending.look(Instant::now(), online);
    // Without the own row (no account) the button is there for an ARC.
    let arc = !s.device.known && if s.demo { computer_rows::demo_arc_only() } else { s.device_arc.look(&api::default_data_dir()) };
    let feed = device_applet::feed(&s.device, now, pending, arc);
    s.feed.set("/device", feed)
}

/// #EXP-2939: a switch of the device popup's rows: it moves at once, and
/// back with the failed action's toast when the holder refused it.
fn computer_switch(shell: &SharedShell, id: String, on: bool, cx: &mut App) {
    let show = |shell: &SharedShell, id: &str, on: bool, cx: &mut App| {
        {
            let mut s = shell.borrow_mut();
            let rows = computer_rows::switched(s.feed.get("/computer").unwrap_or(&Value::Null), id, on);
            s.feed.set("/computer", rows);
        }
        refresh(shell, cx);
    };
    show(shell, &id, on, cx);
    if shell.borrow().demo {
        return;
    }
    let (tx, rx) = flume::bounded(1);
    computer_rows::switch(id.clone(), on, move |went| {
        let _ = tx.send(went);
    });
    let shell = shell.clone();
    cx.spawn(async move |cx| {
        if let Ok(Err(why)) = rx.recv_async().await {
            let _ = cx.update(|cx| {
                show(&shell, &id, !on, cx);
                failed_action(&shell, if on { "turn on" } else { "turn off" }, computer_rows::thing(&id), &why, cx);
                refresh(&shell, cx);
            });
        }
    })
    .detach();
}

/// #EDE-293: the applet's Reconnect: the holder's watchdog reconnects now;
/// no holder to take it is the failed action's toast.
fn device_reconnect(shell: &SharedShell, cx: &mut App) {
    shell.borrow_mut().device_pending.start(Instant::now());
    device_follow(shell);
    refresh(shell, cx);
    if shell.borrow().demo {
        return;
    }
    let (tx, rx) = flume::bounded::<bool>(1);
    device_applet::reconnect(move |taken| {
        let _ = tx.send(taken);
    });
    let shell = shell.clone();
    cx.spawn(async move |cx| {
        let taken = rx.recv_async().await.unwrap_or(false);
        if !taken {
            let _ = cx.update(|cx| {
                shell.borrow_mut().device_pending = Default::default();
                device_follow(&shell);
                failed_action(&shell, "reconnect", "this device", "The Exponential app is not running", cx);
                refresh(&shell, cx);
            });
        }
    })
    .detach();
}

/// `/needsYou`: the installs waiting for approval count too (the app's rule,
/// `ui::install_approval::counted`); this install waiting shows the list.
fn needs_feed(s: &Shell) -> Value {
    let mut feed = inbox::needs_you_feed(&s.needs_you);
    feed["count"] = json!(s.needs_you.len() + s.installs.count());
    feed
}

/// #EXP-2782: the Local desktops from the index (the IDE's too, #EDE-65:
/// its new or renamed desktops show); the open one closes when it went.
/// With no login and none open, the index's current opens (there is
/// always somewhere to be); the Engine follows.
fn local_refresh(shell: &SharedShell, cx: &mut App) {
    shell.borrow_mut().workspaces.desktops.reload();
    let desktops = shell.borrow().workspaces.local_list();
    if desktops != shell.borrow().model.local.desktops {
        dispatch(shell, ShellEvent::LocalSet { desktops }, cx);
    }
    let fallback = {
        let s = shell.borrow();
        (s.model.local.open.is_none() && s.workspaces.session_account().is_none() && !s.workspaces.demo()).then(|| s.workspaces.desktops.current().map(str::to_string)).flatten()
    };
    match fallback {
        Some(id) => local_open(shell, &id, cx),
        None => engine_follow(shell, cx),
    }
}

/// #EXP-2782: opens a Local desktop (a view: the login stays connected);
/// the index remembers it, the Exponential app opens it too
/// (`exponential://local/<id>`), the Engine runs its packages.
fn local_open(shell: &SharedShell, id: &str, cx: &mut App) {
    if let Err(e) = shell.borrow_mut().workspaces.desktops.set_current(id) {
        tracing::warn!("desktops.json: {e}");
    }
    dispatch(shell, ShellEvent::LocalOpen { id: id.into() }, cx);
    // Opened from the start menu: the reducer closed it, the popup goes too.
    if !shell.borrow().model.start_menu.open {
        close(shell, "start-menu", cx);
    }
    if shell.borrow().model.local.open.as_deref() != Some(id) {
        tracing::warn!(id, "no such Local desktop");
        return;
    }
    if !shell.borrow().workspaces.demo() && accounts::ide_send(&accounts::local_deep_link(id)) {
        tracing::info!(id, "the Exponential app opens the Local desktop");
    }
    let changed = shell.borrow().local.as_ref().is_some_and(|d| d.entry.id != id);
    if changed {
        shell.borrow_mut().local = None;
    }
    engine_follow(shell, cx);
}

/// #EXP-2782: back to the login from a Local desktop (nothing with no
/// login: a Local desktop stays open).
fn local_close(shell: &SharedShell, cx: &mut App) {
    if shell.borrow().workspaces.session_account().is_none() && !shell.borrow().workspaces.demo() {
        return;
    }
    dispatch(shell, ShellEvent::LocalClose, cx);
    shell.borrow_mut().local = None;
    engine_follow(shell, cx);
}

/// #EXP-2782: a start-menu issue: a Local desktop's opens that desktop
/// first (its records are there); a team's opens on the login.
fn issue_open(shell: &SharedShell, source: Option<(uicore_model::SourceKind, String)>, identifier: &str, cx: &mut App) {
    match source {
        Some((uicore_model::SourceKind::Local, id)) if shell.borrow().model.local.open.as_deref() != Some(id.as_str()) => local_open(shell, &id, cx),
        Some((uicore_model::SourceKind::Team, _)) => holder_back_from_local(shell, cx),
        _ => {}
    }
    // #EDE-363: the login's issue is the shell's issue window; a Local
    // desktop's stays the app's (its records are there).
    if on_local(shell) {
        ide_open(shell, &issues::issue_deep_link(identifier), cx);
        return;
    }
    page_show(shell, &link_router::issue_key(identifier), cx);
}

/// The Exponential holder on `link` (its single-instance socket).
fn ide_open(shell: &SharedShell, link: &str, cx: &mut App) {
    if shell.borrow().workspaces.demo() {
        tracing::info!(link, "demo: no hand-off");
        return;
    }
    // #AOS-53: the running holder only; nothing on arcOS starts the AppImage.
    if accounts::ide_send(link) {
        bring_forward(shell, &EXPONENTIAL_APPS);
        return;
    }
    holder_down(shell, link, cx);
}

/// #EDE-227: eDE's component runs as the session's helper: the package
/// ships `exponential-app` beside this shell (the compositor, else
/// arcos-device.service, starts it).
fn component_runs() -> bool {
    std::env::current_exe().ok().and_then(|me| me.parent().map(|dir| dir.join("exponential-app"))).is_some_and(|app| app.is_file())
}

/// #EDE-227: a saved pin of the person's own app entry (`standalone`) is
/// the component's: its windows group under the component's app id, so
/// the pin and they are one taskbar button.
fn pinned_as(app: &str, standalone: &[String]) -> String {
    let id = app.trim_end_matches(".desktop");
    if standalone.iter().any(|s| s == id) { apps::COMPONENT_APP_ID.to_string() } else { app.to_string() }
}

/// A saved pin or favourite by the app's one name. The menu's own Files
/// entry is the file manager's where that has one ([`builtin_apps`]).
fn saved_as(installed: &[apps::App], app: &str, standalone: &[String]) -> String {
    let own = app.trim_end_matches(".desktop");
    if let Some(files) = desktop_files::file_manager(installed).filter(|_| own == FILES_APP) {
        return files.to_string();
    }
    apps::panel_id(installed, &pinned_as(app, standalone))
}

/// The Exponential app's ids: one IDE per person, a hand-off target.
const EXPONENTIAL_APPS: [&str; 2] = ["at.exponential", "at.exponential.staging"];

/// #EDE-273: a taskbar button's launch: the shell's own System Settings
/// opens its window, any other app launches.
fn launch_or_own(shell: &SharedShell, app: &str, cx: &mut App) {
    let wanted = app.trim_end_matches(".desktop");
    let running = widgets::engines(shell).into_iter().find(|e| e.borrow().has(wanted));
    if let Some(engine) = running {
        // #VAPP-273: an app on the Engine: its window, in this process, over
        // the focused one (it is the person's press).
        let opened = engine::open_app(&engine, wanted, cx);
        bring_forward(shell, &opened.iter().map(String::as_str).collect::<Vec<_>>());
        return;
    }
    let in_holder = shell.borrow().holder_apps.iter().find(|a| a.is(wanted)).cloned();
    if wanted == system_settings::APP_ID {
        settings_show(shell, cx);
    } else if let Some(app) = in_holder.as_ref().filter(|a| a.outdated()) {
        failed_action(shell, "open", &app.name, OUTDATED_APP, cx);
    } else if let Some(app) = in_holder {
        let key = engine::EngineApp::holder_key(app.key());
        route_open(shell, &key, link_router::Route::Holder(key.clone()), cx);
    } else if EXPONENTIAL_APPS.contains(&wanted) {
        exponential_open(shell, cx);
    } else {
        launch_app(shell, app, cx);
    }
}

/// #AOS-53: the pinned or start-menu "Exponential" entry: its windows to
/// the front when it has some, else the shell's own Chats window (Home's
/// place on arcOS). Never the AppImage, never a holder Home window.
fn exponential_open(shell: &SharedShell, cx: &mut App) {
    if bring_forward(shell, &EXPONENTIAL_APPS) {
        return;
    }
    page_show(shell, "chats", cx);
}

/// Why an app that exists in an older format alone does not open.
const OUTDATED_APP: &str = "It has to be published again before it opens.";

/// #EDE-64: the sidebar hands off to the Exponential app (Inbox, New issue,
/// Needs you, Chats): its window comes forward when one is up, a burst of
/// clicks launches anything once.
fn launch_app(shell: &SharedShell, app: &str, cx: &mut App) {
    let wanted = app.trim_end_matches(".desktop");
    // An installed app the Engine does not run now.
    let idle = shell.borrow().engine_apps.iter().find(|a| a.is(wanted)).map(|a| (a.name.clone(), a.outdated()));
    if let Some((name, outdated)) = idle {
        let why = if outdated { OUTDATED_APP } else { "This version of arcOS can't run it." };
        failed_action(shell, "open", &name, why, cx);
        return;
    }
    let exec = shell.borrow().apps.iter().find(|a| a.id.trim_end_matches(".desktop") == wanted).map(|a| a.exec.clone());
    let Some(exec) = exec else {
        // A pin of a team app while signed out, or of an app that is gone.
        failed_action(shell, "open", "this app", "It is not installed, or you are signed out of Exponential.", cx);
        return;
    };
    if shell.borrow_mut().launches.admit(wanted, Instant::now()) {
        // #EDE-322 (PR C): a root-owned system entry the compositor starts
        // itself (its launcher or screenshot layer may then hold the
        // keyboard); anything else as before.
        let started = system_entry(wanted).is_some_and(|entry| with_ede(shell, |ede| ede.launch_entry(&entry, None)).is_some());
        if !started {
            person_launch(shell, &exec);
        }
    } else {
        tracing::info!(app, "already starting");
    }
}

/// #EDE-224: after a hand-off the app's window comes forward: its window up
/// now (true), else the next one it opens within a launch token's lifetime
/// (the app gets the link on its socket, without a token, so that window
/// opens behind the focused one and the app cannot raise it itself).
fn bring_forward(shell: &SharedShell, apps: &[&str]) -> bool {
    let open = {
        let s = shell.borrow();
        let mine: Vec<_> = s.model.windows.iter().filter(|w| apps.contains(&w.app.as_str())).collect();
        mine.iter().find(|w| w.focused).or(mine.first()).map(|w| w.id.clone())
    };
    if let Some(id) = open.and_then(|id| ede_protocol::WindowId::new(&id).ok()) {
        with_ede(shell, |ede| ede.focus(id));
        return true;
    }
    let mut s = shell.borrow_mut();
    let known: Vec<String> = s.windows.iter().map(|w| w.id.to_string()).collect();
    s.focus_next.arm(apps, known, Instant::now());
    false
}

/// The installed entry for an app id (a window's app_id, a pin), if any:
/// Cinnamon's window tracker's order ([`apps::for_window`]), then (#EDE-242)
/// the Steam game an X11 window's process runs.
fn app_entry<'a>(shell: &'a Shell, app: &str) -> Option<&'a apps::App> {
    apps::for_window(&shell.apps, app).or_else(|| shell.x11_hints.cached(app).and_then(|h| h.steam_game.as_deref()).and_then(|game| apps::for_steam_game(&shell.apps, game)))
}

/// The app's one name on the panel ([`apps::panel_id`]), a Steam game's too.
fn panel_id(shell: &Shell, app: &str) -> String {
    match app_entry(shell, app) {
        Some(entry) if apps::for_window(&shell.apps, app).is_none() => entry.id.trim_end_matches(".desktop").to_string(),
        _ => apps::panel_id(&shell.apps, app),
    }
}

/// The entry's icon, else (#EDE-242) the window's own `_NET_WM_ICON`.
fn app_icon(shell: &Shell, app: &str) -> String {
    app_entry(shell, app)
        .and_then(|a| a.icon.clone())
        // #EDE-227: eDE's component has no start menu entry; its icon is the theme's.
        .or_else(|| EXPONENTIAL_APPS.contains(&app).then(|| apps::icon_file(app)).flatten())
        // #EDE-363: the shell's page windows wear the app's icon.
        .or_else(|| (app == pages::APP_ID).then(|| apps::icon_file(EXPONENTIAL_APPS[0])).flatten())
        .or_else(|| shell.x11_hints.cached(app).and_then(|h| h.icon.clone()))
        .map(|p| format!("file://{}", p.display()))
        .unwrap_or_default()
}

/// #EDE-305: the concept icon of a window the shell itself opens (System
/// Settings, Version history, Connect Exponential), by its app id.
fn shell_window_concept(app: &str) -> Option<&'static str> {
    match app.trim_end_matches(".desktop") {
        system_settings::APP_ID => Some("nav-settings"),
        HISTORY_APP => Some("ui-history"),
        connect::APP_ID => Some("brand-exponential"),
        LOGOUT_APP_ID => Some("nav-sign-out"),
        first_run::APP_ID => Some("nav-getting-started"),
        _ => None,
    }
}

/// The concept icon of a window without a picture of its own: the shell's
/// ([`shell_window_concept`]) or an extension's.
fn window_concept(shell: &Shell, app: &str) -> Option<String> {
    shell_window_concept(app).map(String::from).or_else(|| app_entry(shell, app)?.concept.clone())
}

/// #EDE-297: a taskbar button's tooltip: the title of its one window (Cinnamon's
/// grouped window list), else the app's name.
fn button_tooltip(shell: &Shell, name: &str, windows: &[Value]) -> String {
    let [one] = windows else { return name.to_string() };
    one.as_str().and_then(|id| shell.model.windows.iter().find(|w| w.id == id)).map(|w| w.title.trim()).filter(|t| !t.is_empty()).map_or_else(|| name.to_string(), String::from)
}

/// The entry's name, else (#EDE-242, Cinnamon's window-backed app) a
/// window's title, else the id.
fn app_name(shell: &Shell, app: &str) -> String {
    app_entry(shell, app)
        .map(|a| a.name.clone())
        // #EDE-227: eDE's component (no start menu entry).
        .or_else(|| (EXPONENTIAL_APPS.contains(&app) || app == pages::APP_ID).then(|| "Exponential".to_string()))
        .or_else(|| shell.windows.iter().filter(|w| w.app_id.as_deref() == Some(app)).find_map(|w| w.title.clone().filter(|t| !t.is_empty())))
        .unwrap_or_else(|| app.to_string())
}

/// #EDE-242: the X11 hints of every class no entry names, read once.
fn learn_x11_apps(shell: &mut Shell, list: &[ede_protocol::WindowInfo]) {
    for w in list.iter().filter(|w| w.x11 && !w.protected) {
        let Some(class) = w.app_id.as_deref() else { continue };
        if shell.x11_hints.cached(class).is_none() && apps::for_window(&shell.apps, class).is_none() {
            shell.x11_hints.lookup(class);
        }
    }
}

/// #EDE-254: the desktop notifications of `app` (by its id, its entry's id
/// or its name, as the sender names itself), the group's notification badge.
fn app_notifications(shell: &Shell, app: &str) -> usize {
    let entry = app_entry(shell, app);
    let names: Vec<String> = [Some(app.trim_end_matches(".desktop").to_string()), entry.map(|e| e.id.trim_end_matches(".desktop").to_string()), entry.map(|e| e.name.clone())].into_iter().flatten().filter(|n| !n.is_empty()).collect();
    shell.notifications.list.iter().filter(|n| names.iter().any(|name| name.eq_ignore_ascii_case(n.app.trim_end_matches(".desktop")))).count()
}

/// #EDE-254: what the group's menu knows beyond the model: the outputs, the
/// app's windows' output and maximized state, its recent files and its
/// desktop entry's actions.
fn taskbar_menu_context(shell: &Shell, app: &str) -> uicore_model::TaskbarMenuContext {
    let windows = shell
        .model
        .windows
        .iter()
        .filter(|w| w.app == app)
        .filter_map(|w| {
            let info = shell.windows.iter().find(|i| i.id.as_str() == w.id)?;
            let output = output_of(&shell.person_outputs, info).and_then(|o| shell.person_outputs.iter().position(|p| *p == o)).unwrap_or(0);
            Some((w.id.clone(), uicore_model::WindowFacts { output, maximized: info.maximized, sticky: info.sticky }))
        })
        .collect();
    let entry = app_entry(shell, app);
    let (recent, actions) = match entry {
        Some(e) if !demo() => (taskbar_menu::recent(&e.id), taskbar_menu::menu_actions(&taskbar_menu::actions(&e.id))),
        _ => (Vec::new(), Vec::new()),
    };
    uicore_model::TaskbarMenuContext { outputs: shell.person_outputs.len().max(1), windows, recent, actions, entry: entry.is_some() }
}

/// Mint's category glyphs for the start menu's column.
fn category_icon(id: &str) -> &'static str {
    match id {
        "all" => "nav-apps",
        "favourites" => "ui-pin",
        "exponential" => "brand-exponential",
        "accessories" => "ui-properties",
        "administration" => "nav-settings",
        "education" => "ui-help",
        "games" => "ui-run",
        "graphics" => "ui-edit",
        "internet" => "ui-link",
        "office" => "ui-file",
        "programming" => "nav-terminal",
        "science" => "ui-info",
        "sound-video" => "media-volume-up",
        _ => "nav-apps",
    }
}

/// What the documents need on top of the reducer's `/shell`: names and
/// icons for apps, the start menu.
fn decorate_shell(shell: &Shell, mut value: Value) -> Value {
    if let Some(buttons) = value["taskbar"]["buttons"].as_array_mut() {
        for b in buttons {
            let app = b["app"].as_str().unwrap_or_default().to_string();
            // #EDE-276: the button's key (its app while grouped, its window ungrouped).
            let key = b["key"].as_str().unwrap_or_default().to_string();
            let name = app_name(shell, &app);
            // #EDE-297: the button's tooltip: its one window's title, else the app's name.
            b["tooltip"] = json!(button_tooltip(shell, &name, b["windows"].as_array().map(Vec::as_slice).unwrap_or_default()));
            b["name"] = json!(name);
            b["icon"] = json!(app_icon(shell, &app));
            // #EDE-305: the shell's own windows wear their concept icon (no theme file to find).
            let concept = window_concept(shell, &app);
            b["builtin"] = json!(concept.is_some());
            b["concept"] = json!(concept.as_deref().unwrap_or("nav-apps"));
            // #EDE-254: grouped-window-list's badges: the window count on a
            // group of two or more, the app's notification count.
            b["count"] = json!(b["windows"].as_array().map_or(0, Vec::len));
            b["notifications"] = json!(app_notifications(shell, &app));
            b["menu"] = json!(uicore_model::taskbar_menu(&shell.model, &key, &taskbar_menu_context(shell, &app)));
            // #EDE-255: the demands-attention highlight, flashing first
            // (the goldens: lit for good).
            let since = shell.urgent_since.get(&key);
            b["urgentLit"] = json!(since.is_some_and(|t| demo() || uicore_model::urgent_lit(t.elapsed().as_millis() as u64)));
            b["menuOpen"] = json!(shell.model.taskbar.menu.as_deref() == Some(key.as_str()) || (demo() && std::env::var("EDE_SHELL_DEMO_TASKBAR_MENU").is_ok_and(|open| open == key)));
        }
    }
    // Settings' Workspaces page lists them.
    let workspaces: Vec<Value> = uicore_model::workspace_badges(&shell.model)
        .into_iter()
        .map(|b| json!({"index": b.index, "label": format!("Workspace {}", b.index + 1), "active": b.active, "count": b.count, "countText": if b.count == 0 { String::new() } else { b.count.to_string() }}))
        .collect();
    value["workspaces"]["rows"] = Value::Array(workspaces);
    let current_category = shell.model.start_menu.category.clone();
    if let Some(categories) = value["startMenu"]["categories"].as_array_mut() {
        for c in categories {
            let id = c["id"].as_str().unwrap_or_default().to_string();
            c["icon"] = json!(category_icon(&id));
            c["selected"] = json!(id == current_category);
        }
    }
    if let Some(apps) = value["startMenu"]["apps"].as_array_mut() {
        for a in apps {
            let id = a["id"].as_str().unwrap_or_default().to_string();
            a["icon"] = json!(app_icon(shell, &id));
        }
    }
    value["startMenu"]["nav"] = start_menu_nav(shell);
    value
}

/// #EDE-258: `/shell/startMenu/nav`: Cinnamon's columns over the holder's
/// tree, Local and the app groups (uicore shell.json `startMenuNav`), the
/// apps' pictures and the keyboard's selection on top.
fn start_menu_nav(shell: &Shell) -> Value {
    let tree: Vec<uicore_model::StartMenuNode> = shell.holder_feeds.tree().iter().filter_map(|node| serde_json::from_value(node.clone()).ok()).collect();
    let nav = uicore_model::start_menu_nav(&shell.model, &tree, &shell.local_tree, &shell.menu_apps, favourites_of(shell), start_menu::settings_modules(), &shell.menu_files.index, &shell.issue_hits);
    let mut nav = serde_json::to_value(nav).unwrap_or(Value::Null);
    let remove = shell.model.start_menu.open && remove_tool().is_some();
    for row in nav["rows"].as_array_mut().into_iter().flatten() {
        if let Some(app) = row["target"]["app"].as_str().map(String::from) {
            let icon = app_icon(shell, &app);
            if !icon.is_empty() {
                // The app's own picture in place of the concept glyph.
                row["image"] = json!(icon);
                row["icon"] = Value::Null;
            } else if let Some(concept) = app_entry(shell, &app).and_then(|a| a.concept.as_deref()) {
                row["icon"] = json!(concept);
            }
            // #AOS-34: its right-click menu.
            if shell.model.start_menu.open {
                row["app"] = json!(app);
                row["menu"] = app_menu(shell.model.taskbar.pinned.contains(&app), favourites_of(shell).contains(&app), entry_path(&app).is_some(), remove);
            }
        }
    }
    nav["places"] = json!(shell.menu_files.places);
    start_menu::draw(&mut nav, &shell.menu_selection, &shell.model.start_menu.query);
    nav
}

/// #AOS-34: the start menu's favourites.
fn favourites_of(shell: &Shell) -> &[String] {
    shell.favourites.as_deref().unwrap_or(&shell.model.taskbar.pinned)
}

/// Mint's own tool that removes an app by its desktop entry.
fn remove_tool() -> Option<&'static str> {
    static TOOL: std::sync::OnceLock<Option<&'static str>> = std::sync::OnceLock::new();
    *TOOL.get_or_init(|| ["mint-remove-application", "cinnamon-remove-application"].into_iter().find(|t| std::env::var_os("PATH").is_some_and(|p| std::env::split_paths(&p).any(|d| d.join(t).exists()))))
}

/// #AOS-34: an app's menu in the start menu, Cinnamon's; `entry` = it has a
/// desktop entry (the shell's own pages have none), `remove` = there is a
/// tool that uninstalls it.
fn app_menu(pinned: bool, favourite: bool, entry: bool, remove: bool) -> Value {
    let mut items = vec![if pinned { json!({"label": "Remove from panel", "value": "panel", "icon": "ui-unpin"}) } else { json!({"label": "Add to panel", "value": "panel", "icon": "ui-pin"}) }];
    if entry {
        items.push(json!({"label": "Add to desktop", "value": "desktop", "icon": "ui-device"}));
    }
    items.push(if favourite { json!({"label": "Remove from favourites", "value": "favourite", "icon": "ui-star-off"}) } else { json!({"label": "Add to favourites", "value": "favourite", "icon": "star"}) });
    if entry {
        items.push(json!({"kind": "separator"}));
        items.push(json!({"label": "Properties", "value": "properties", "icon": "ui-info"}));
        if remove {
            items.push(json!({"label": "Uninstall", "value": "uninstall", "icon": "ui-delete"}));
        }
    }
    Value::Array(items)
}

/// #AOS-34: the sound applet's menu.
fn sound_menu(sound: &Value) -> Value {
    json!([
        {"kind": "checkbox", "label": "Mute output", "value": "mute", "checked": sound["muted"].as_bool() == Some(true)},
        {"kind": "checkbox", "label": "Mute microphone", "value": "mute-mic", "checked": sound["micMuted"].as_bool() == Some(true)},
        {"kind": "separator"},
        {"label": "Sound settings", "value": "page:sound", "icon": "media-volume-up"},
    ])
}

/// `/applets`: what the taskbar's applet buttons show, from the services.
fn applets_json(services: &Value) -> Value {
    let network = &services["network"];
    let network_icon = if network["available"].as_bool() != Some(true) {
        "ui-offline"
    } else if network["wiredConnected"].as_bool() == Some(true) {
        "ede-wired"
    } else if network["wifiEnabled"].as_bool() == Some(false) {
        "ui-offline"
    } else {
        "ede-wifi"
    };
    let sound = &services["sound"];
    let volume = sound["volume"].as_u64().unwrap_or(0);
    let sound_icon = if sound["muted"].as_bool() == Some(true) {
        "media-volume-mute"
    } else if volume == 0 {
        "media-volume-off"
    } else if volume < 50 {
        "media-volume-down"
    } else {
        "media-volume-up"
    };
    let bluetooth = &services["bluetooth"];
    let battery = &services["power"]["battery"];
    let charging = battery["state"].as_str() == Some("charging") || battery["state"].as_str() == Some("full");
    // #EDE-297: the status icons' tooltips, Cinnamon's ("Wired, connected", "Volume 40 %").
    let battery_tip = match (battery["percent"].as_u64(), services["power"]["batteryText"].as_str().filter(|t| !t.is_empty())) {
        (_, Some(text)) => format!("Battery {text}"),
        (Some(p), None) => format!("Battery {p} %"),
        _ => "Battery".into(),
    };
    json!({
        "network": {"icon": network_icon, "tooltip": network_tooltip(network)},
        "sound": {"icon": sound_icon, "tooltip": sound_tooltip(sound), "menu": sound_menu(sound)},
        "bluetooth": {"show": bluetooth["available"].as_bool() == Some(true) && bluetooth["powered"].as_bool() == Some(true)},
        "battery": {"show": battery["present"].as_bool() == Some(true), "icon": if charging { "ede-battery-charging" } else { "ede-battery" }, "tooltip": battery_tip},
        // #EDE-245: Cinnamon's printers applet "When printers exist", its
        // removable-drives applet while one is mounted.
        "printers": {"show": services["printers"]["printers"].as_array().is_some_and(|p| !p.is_empty())},
        "drives": {"show": services["disks"]["removable"].as_array().is_some_and(|d| !d.is_empty())},
        // #EDE-315: the shell's clipboard manager always runs.
        "clipboard": {"show": true},
    })
}

/// #EDE-297: the network icon's tooltip: the connection it shows.
fn network_tooltip(network: &Value) -> String {
    if network["available"].as_bool() != Some(true) {
        return "Network unavailable".into();
    }
    if network["wiredConnected"].as_bool() == Some(true) {
        return "Wired, connected".into();
    }
    if network["wifiEnabled"].as_bool() == Some(false) {
        return "Wi-Fi off".into();
    }
    let ssid = network["accessPoints"].as_array().and_then(|aps| aps.iter().find(|ap| ap["active"].as_bool() == Some(true))).and_then(|ap| ap["ssid"].as_str()).filter(|s| !s.is_empty());
    match (network["connected"].as_bool() == Some(true), ssid) {
        (true, Some(ssid)) => format!("Wi-Fi, connected to {ssid}"),
        (true, None) => "Connected".into(),
        (false, _) => "Disconnected".into(),
    }
}

/// #EDE-297: the sound icon's tooltip: the output volume.
fn sound_tooltip(sound: &Value) -> String {
    match (sound["available"].as_bool() == Some(true), sound["volume"].as_u64()) {
        (false, _) | (true, None) => "No output devices".into(),
        (true, Some(_)) if sound["muted"].as_bool() == Some(true) => "Volume muted".into(),
        (true, Some(v)) => format!("Volume {v} %"),
    }
}

/// The popup documents anchored at `component` of `parent`.
fn popups_of(shell: &Shell, parent: &str, component: &str) -> Vec<String> {
    let ui = shell.ui.lock().unwrap_or_else(|p| p.into_inner());
    ui.documents()
        .filter(|d| matches!(&d.surface, SurfaceHeader::Popup { popup, .. } if popup.parent == parent && popup.anchor == component))
        .map(|d| d.name.clone())
        .collect()
}

/// #EDE-318: the primary output in `/outputs` (the one that says so, else
/// the first): the taskbar's.
fn primary_output_json(shell: &Shell) -> Option<&Value> {
    let outputs = shell.feed.get("/outputs").and_then(Value::as_array)?;
    outputs.iter().find(|o| o["primary"].as_bool() == Some(true)).or_else(|| outputs.first())
}

/// #EDE-318: the person's primary output (the one that says so, else the first).
fn primary_of(outputs: &[ede_protocol::OutputInfo]) -> Option<&ede_protocol::OutputInfo> {
    outputs.iter().filter(|o| o.is_persons()).find(|o| o.primary).or_else(|| outputs.iter().find(|o| o.is_persons()))
}

/// The primary output's logical size (the goldens' headless output, the
/// session's primary), 1280×720 without a compositor.
fn output_size(shell: &Shell) -> (u32, u32) {
    primary_output_json(shell)
        .and_then(|o| Some((o["width"].as_u64()? as u32, o["height"].as_u64()? as u32)))
        .filter(|(w, h)| *w > 0 && *h > 0)
        .unwrap_or((1280, 720))
}

/// The person outputs' x, y, width, height.
fn person_outputs(outputs: &[ede_protocol::OutputInfo]) -> Vec<(i32, i32, i32, i32)> {
    outputs.iter().filter(|o| o.is_persons()).map(|o| (o.x, o.y, o.width, o.height)).collect()
}

/// #EDE-225: the output most of `window` is on, as the compositor picks the
/// output a shell overlay that names none opens on.
fn output_of(outputs: &[(i32, i32, i32, i32)], window: &ede_protocol::WindowInfo) -> Option<(i32, i32, i32, i32)> {
    let overlap = |&(x, y, w, h): &(i32, i32, i32, i32)| {
        let width = (x + w).min(window.x + window.width) - x.max(window.x);
        let height = (y + h).min(window.y + window.height) - y.max(window.y);
        if width > 0 && height > 0 { width as i64 * height as i64 } else { 0 }
    };
    outputs.iter().copied().filter(|o| overlap(o) > 0).max_by_key(overlap)
}

/// #EDE-225: the logical size of the output the switcher opens on: the
/// focused window's, else the first.
fn focused_output_size(shell: &Shell) -> (u32, u32) {
    let focused = shell.windows.iter().find(|w| w.focused && w.is_persons() && !w.minimized);
    focused.and_then(|w| output_of(&shell.person_outputs, w)).filter(|o| o.2 > 0 && o.3 > 0).map(|o| (o.2 as u32, o.3 as u32)).unwrap_or_else(|| output_size(shell))
}

/// A stretched axis (anchored to both of its edges) sized to the output,
/// since the window takes the size it asks for; the sidebar the rail's
/// width and exclusive zone (`shell-layout.json`), standing on the taskbar
/// (#EDE-65); any other document's as written.
fn header_for(shell: &Shell, doc: &Document) -> SurfaceHeader {
    let out = output_size(shell);
    let mut header = layer_header(doc, out);
    // The Alt-Tab popup hugs its tiles (#EDE-65), capped at the output it
    // opens on (#EDE-225: the focused window's).
    if let (true, SurfaceHeader::Layer { size, .. }) = (doc.name == "switcher", &mut header) {
        size.width = Some(switcher_width(uicore_model::alt_tab_order(&shell.model).len(), focused_output_size(shell).0));
    }
    // #AOS-28: the overviews fit the output they open on.
    if let (true, SurfaceHeader::Layer { size, .. }) = (doc.name == "expo", &mut header) {
        let (width, height) = expo_size(uicore_model::workspace_badges(&shell.model).len(), out);
        (size.width, size.height) = (Some(width), Some(height));
    }
    if let (true, SurfaceHeader::Layer { size, .. }) = (doc.name == "scale", &mut header) {
        let (width, height) = scale_size(shell.model.windows.iter().filter(|w| w.workspace == shell.model.workspaces.active).count(), out);
        (size.width, size.height) = (Some(width), Some(height));
    }
    // #EDE-369: the Agent spaces window opens at the size spaces.json gives
    // it on the display; a window the person moves and resizes from there.
    if let (true, SurfaceHeader::Window { window, .. }) = (doc.name == spaces::VIEW, &mut header) {
        let (width, height) = spaces::Spaces::opening_size(first_display(shell));
        window.size.width = width;
        window.size.height = height;
    }
    // #EDE-253: the window menu's one-pixel layer stands at its point.
    if let (true, SurfaceHeader::Layer { margin, .. }, Some(menu)) = (doc.name == window_menu::DOCUMENT, &mut header, shell.window_menu.as_ref()) {
        let (left, top) = window_menu::margin_on(&shell.person_outputs, menu.x, menu.y);
        margin.left = left;
        margin.top = top;
    }
    // #AOS-34: the desktop menu's stands at its point the same way.
    if let (true, SurfaceHeader::Layer { margin, .. }, Some(menu)) = (doc.name == desktop_files::MENU, &mut header, shell.desktop_menu.as_ref()) {
        let (left, top) = window_menu::margin_on(&shell.person_outputs, menu.x, menu.y);
        margin.left = left;
        margin.top = top;
    }
    taskbar_popup_room(&mut header, popup_output_size(shell));
    header
}

/// #EDE-168: the size a taskbar popup measures its room on: the
/// compositor's first output (the goldens' demo feeds sample outputs to the
/// Displays page, never the headless output the shell stands on).
fn popup_output_size(shell: &Shell) -> (u32, u32) {
    shell.first_output.filter(|o| o.2 > 0 && o.3 > 0).map(|o| (o.2 as u32, o.3 as u32)).unwrap_or_else(|| output_size(shell))
}

/// #EDE-168: a taskbar popup never reaches past the output's work area: it
/// stands on its button, at most the height above the taskbar less the
/// panel's margin (854×534 logical, 1280×800 at 1.5: the sound applet's
/// 600 became 476). Its root follows ([`size_root`]) and its content
/// scrolls; a root that hugs its content takes the window down to it
/// ([`fit_popups`]). #EDE-259: and never wider than the output less the
/// panel's margin either side (Cinnamon's menu shrinks to the work area:
/// an 860 px start menu on an 854 px output was cut off at the right).
fn taskbar_popup_room(header: &mut SurfaceHeader, (out_w, out_h): (u32, u32)) {
    use ede_ui::surface::Placement;
    let SurfaceHeader::Popup { popup, .. } = header else { return };
    if popup.parent != "taskbar" || !matches!(popup.placement, Placement::TopStart | Placement::TopEnd) {
        return;
    }
    let layout = shell_layout();
    let room = out_h.saturating_sub(layout.taskbar_height + layout.panel_margin).max(1);
    popup.size.height = popup.size.height.min(room);
    let room_w = out_w.saturating_sub(2 * layout.panel_margin).max(1);
    popup.size.width = popup.size.width.min(room_w);
}

/// #EDE-168: the open taskbar popups (every tick): drawn again when the
/// output's room for them changed (an output that arrived or changed after
/// the popup opened), their windows at their roots' laid-out heights (a
/// popup's rows arrive after it opened).
/// #EXP-2555: wakes the main loop from the shell's own side (a surface
/// opened or closed: a taskbar popup fits its content from the next turn).
static LOOP_WAKE: std::sync::OnceLock<flume::Sender<()>> = std::sync::OnceLock::new();

fn wake_loop() {
    if let Some(wake) = LOOP_WAKE.get() {
        let _ = wake.try_send(());
    }
}

/// #EXP-2555: `rx` again, its every message also waking the main loop
/// (`wake`): a thread forwards it (no producer changes its channel).
fn woken<T: Send + 'static>(rx: mpsc::Receiver<T>, wake: &flume::Sender<()>) -> mpsc::Receiver<T> {
    let (tx, out) = mpsc::channel();
    let wake = wake.clone();
    let _ = std::thread::Builder::new().name("ede-shell-wake".into()).spawn(move || {
        while let Ok(value) = rx.recv() {
            if tx.send(value).is_err() {
                return;
            }
            let _ = wake.try_send(());
        }
    });
    out
}

/// [`woken`] for a flume channel.
fn woken_flume<T: Send + 'static>(rx: flume::Receiver<T>, wake: &flume::Sender<()>) -> flume::Receiver<T> {
    let (tx, out) = flume::unbounded();
    let wake = wake.clone();
    let _ = std::thread::Builder::new().name("ede-shell-wake".into()).spawn(move || {
        while let Ok(value) = rx.recv() {
            if tx.send(value).is_err() {
                return;
            }
            let _ = wake.try_send(());
        }
    });
    out
}

/// The room a hosted Menu has (a tray item's dbusmenu, an app's context
/// menu, each standing on the panel's edge): the output's height less the
/// taskbar and the panel's margin, as a taskbar popup's ([`taskbar_popup_room`]).
/// A taller one stops there and its rows scroll (Diodon's clipboard history
/// with many entries stood off the top of the screen).
fn hosted_menu_room((_, out_h): (u32, u32)) -> f32 {
    let layout = shell_layout();
    out_h.saturating_sub(layout.taskbar_height + layout.panel_margin).max(1) as f32
}

/// #AOS-32: tells the compositor where the panel shows each window's button
/// (a window minimizes towards its own), when that changed. `false`: one is
/// not drawn yet.
fn tell_window_buttons(shell: &SharedShell, cx: &mut App) -> bool {
    let mut all = true;
    let buttons = {
        let s = shell.borrow();
        let (Some(output), Some(region)) = (primary_output_json(&s), s.surfaces.region("taskbar")) else { return true };
        let at = |key: &str| output[key].as_i64().unwrap_or_default() as i32;
        let (left, top) = (at("x"), at("y") + at("height") - shell_layout().taskbar_height as i32);
        let view = region.view.read(cx);
        let mut buttons = Vec::new();
        for b in uicore_model::taskbar_buttons(&s.model) {
            let Some(bounds) = view.painted_bounds(&format!("button.{}", eui_core::list::instance_segment(&b.key))) else {
                all = false;
                continue;
            };
            let px = |p: gpui::Pixels| f32::from(p).round() as i32;
            for window in b.windows.iter().filter_map(|w| ede_protocol::WindowId::new(w.as_str()).ok()) {
                buttons.push(ede_protocol::WindowButton { window, x: left + px(bounds.origin.x), y: top + px(bounds.origin.y), width: px(bounds.size.width), height: px(bounds.size.height) });
            }
        }
        if buttons == s.window_buttons || s.ede.is_none() {
            return all;
        }
        buttons
    };
    shell.borrow_mut().window_buttons = buttons.clone();
    with_ede(shell, |ede| ede.call(ede_protocol::Request::SetWindowButtons { buttons }));
    all
}

fn fit_popups(shell: &SharedShell, cx: &mut App) {
    let room = hosted_menu_room(popup_output_size(&shell.borrow()));
    shell.borrow_mut().surfaces.set_hosted_room(Some(room), cx);
    // #EDE-305: the Connect dialog hugs its content as its state changes
    // (#EDE-361: the New composer too).
    for dialog in [connect::DOCUMENT, LOGOUT_DOCUMENT, composer::DOCUMENT] {
        if shell.borrow().surfaces.is_open(dialog) && shell.borrow_mut().surfaces.fit_popup(dialog, CONNECT_MAX_HEIGHT, cx) {
            tracing::info!(document = dialog, "dialog fitted");
        }
    }
    let open: Vec<Document> = {
        let s = shell.borrow();
        let ui = s.ui.lock().unwrap_or_else(|p| p.into_inner());
        ui.documents()
            .filter(|d| matches!(&d.surface, SurfaceHeader::Popup { popup, .. } if popup.parent == "taskbar"))
            .filter(|d| s.surfaces.is_open(&d.name))
            .cloned()
            .collect()
    };
    shell.borrow_mut().popup_rooms.retain(|n, _| open.iter().any(|d| &d.name == n));
    for doc in open {
        let SurfaceHeader::Popup { popup, .. } = header_for(&shell.borrow(), &doc) else { continue };
        let room = popup.size.height;
        let before = shell.borrow_mut().popup_rooms.insert(doc.name.clone(), (popup.size.width, room));
        if before.is_some_and(|b| b != (popup.size.width, room)) {
            let (drawn, feed) = {
                let s = shell.borrow();
                (drawn_now(&s, &doc), s.feed.clone())
            };
            shell.borrow_mut().surfaces.redraw(&drawn, &feed, cx);
            tracing::info!(document = %doc.name, room, "popup room changed");
        }
        if shell.borrow_mut().surfaces.fit_popup(&doc.name, room as f32, cx) {
            tracing::info!(document = %doc.name, "popup fitted");
        }
    }
}

/// [`header_for`] on an output of `(out_w, out_h)` logical px.
fn layer_header(doc: &Document, (out_w, out_h): (u32, u32)) -> SurfaceHeader {
    let mut header = doc.surface.clone();
    if let SurfaceHeader::Layer { size, exclusive_zone, anchor, margin, .. } = &mut header {
        let layout = shell_layout();
        // #EDE-65: a stretched surface keeps its margins (Settings stands on the taskbar).
        if anchor.contains(&ede_ui::surface::Edge::Left) && anchor.contains(&ede_ui::surface::Edge::Right) {
            size.width = Some(out_w.saturating_sub(margin.left + margin.right).max(1));
        }
        if anchor.contains(&ede_ui::surface::Edge::Top) && anchor.contains(&ede_ui::surface::Edge::Bottom) {
            let taskbar = if doc.name == "sidebar" { layout.taskbar_height } else { 0 };
            size.height = Some(out_h.saturating_sub(margin.top + margin.bottom + taskbar).max(1));
        }
        if doc.name == "sidebar" {
            size.width = Some(layout.rail_width);
            if *exclusive_zone > 0 {
                *exclusive_zone = layout.rail_width as i32;
            }
        }
    }
    header
}

/// A layer document's root takes the surface's size in px (`100%` of a
/// layer window is whatever it was opened at); a popup's root is at most
/// its window's height (#EDE-168: [`taskbar_popup_room`]).
fn size_root(doc: &mut Document, header: &SurfaceHeader) {
    if let (SurfaceHeader::Popup { popup, .. }, ede_ui::Body::Nested(root)) = (header, &mut doc.body) {
        let (room, room_w) = (popup.size.height, popup.size.width);
        let style = root.style.get_or_insert_with(Default::default);
        if style.get("height").and_then(Value::as_f64).is_some_and(|h| h > room as f64) {
            style.insert("height".into(), json!(room));
        }
        style.insert("maxHeight".into(), json!(room));
        // #EDE-259: a root wider than its window takes the window's width.
        if style.get("width").and_then(Value::as_f64).is_some_and(|w| w > room_w as f64) {
            style.insert("width".into(), json!(room_w));
        }
        return;
    }
    let SurfaceHeader::Layer { size, .. } = header else { return };
    if let ede_ui::Body::Nested(root) = &mut doc.body {
        let style = root.style.get_or_insert_with(Default::default);
        if let Some(w) = size.width {
            style.insert("width".into(), json!(w));
        }
        if let Some(h) = size.height {
            style.insert("height".into(), json!(h));
        }
    }
}

/// The order layer documents open in: the ground first, then the taskbar
/// (its exclusive zone takes the whole bottom edge, #EDE-65), then the
/// sidebar (the rail on the left edge above it), then the others by name.
/// smithay arranges layer surfaces in the order they were mapped.
fn layer_rank(doc: &Document) -> (u8, String) {
    let rank = match (&doc.surface, doc.name.as_str()) {
        (SurfaceHeader::Layer { layer: DocLayer::Background, .. }, _) => 0,
        (_, "taskbar") => 1,
        (_, "panel") => 1,
        (_, "sidebar") => 2,
        _ => 3,
    };
    (rank, doc.name.clone())
}

/// THE document as the shell draws it (#EDE-141): the file's, without the
/// IDE's sidebar parts, the root at the surface's size, the header it opens
/// with. Every load goes through it: an open, an edit on disk, an output
/// change.
fn as_drawn(doc: &Document, header: SurfaceHeader) -> Document {
    let mut doc = doc.clone();
    drawn(&mut doc);
    applets::now().arrange(&mut doc);
    if doc.name == assistant_chat::DOCUMENT {
        chat_patch(&COMPOSER_PROPS.with(|props| props.borrow().clone()), &mut doc);
    }
    size_root(&mut doc, &header);
    doc.surface = header;
    doc
}

/// [`as_drawn`] on the output of now.
fn drawn_now(shell: &Shell, doc: &Document) -> Document {
    let header = header_for(shell, doc);
    let expo = match &header {
        SurfaceHeader::Layer { size, .. } if doc.name == "expo" => size.height,
        _ => None,
    };
    let mut drawn = as_drawn(doc, header);
    if let Some(height) = expo {
        let tile = expo_tile(uicore_model::workspace_badges(&shell.model).len(), height);
        uicore_gpui::inline::set_style(&mut drawn, "tile", "height", json!(tile));
    }
    designed(shell, &mut drawn);
    drawn
}

/// #EDE-238: documents eDE never draws: the left rail (the start menu's
/// tree is the navigation; the IDE still mounts `sidebar`). #EDE-360: the
/// chat is the Assistant's own window again (`assistant_chat`).
pub(crate) const NOT_DRAWN: &[&str] = &["sidebar"];

fn open_layer(shell: &SharedShell, doc: &Document, cx: &mut App) {
    if NOT_DRAWN.contains(&doc.name.as_str()) {
        return;
    }
    let (doc, feed) = {
        let s = shell.borrow();
        (drawn_now(&s, doc), s.feed.clone())
    };
    if shell.borrow_mut().surfaces.open_layer(&doc, &feed, cx) {
        let mut s = shell.borrow_mut();
        let next = s.layers_opened.values().max().map_or(1, |n| n + 1);
        s.layers_opened.insert(doc.name.clone(), next);
    }
    wake_loop();
}

fn close(shell: &SharedShell, name: &str, cx: &mut App) {
    shell.borrow_mut().surfaces.close(name, cx);
    // #EDE-315, #AOS-3: what a popup held goes with it.
    let changed = {
        let mut s = shell.borrow_mut();
        match name {
            clipboard::POPUP if s.clipboard.target.is_some() || s.clipboard.popup.qr.is_some() || s.clipboard.popup.confirming_clear => {
                s.clipboard.target = None;
                s.clipboard.popup.qr = None;
                s.clipboard.popup.confirming_clear = false;
                true
            }
            _ => false,
        }
    };
    if changed {
        clipboard_feed(shell);
    }
    widgets::closed(shell, name, cx);
    wake_loop();
}

fn toggle_popup(shell: &SharedShell, name: &str, cx: &mut App) {
    if shell.borrow().surfaces.is_open(name) {
        close(shell, name, cx);
        return;
    }
    let Some(doc) = document(&shell.borrow(), name) else { return };
    if name == clipboard::POPUP {
        clipboard_opening(shell);
    }
    // #EDE-168: at the room the output has for it.
    let doc = drawn_now(&shell.borrow(), &doc);
    if let SurfaceHeader::Popup { popup, .. } = &doc.surface {
        shell.borrow_mut().popup_rooms.insert(name.to_string(), (popup.size.width, popup.size.height));
    }
    let feed = shell.borrow().feed.clone();
    shell.borrow_mut().popups_opened.insert(name.to_string(), now_ms());
    shell.borrow_mut().surfaces.open_popup(&doc, &feed, cx);
    if name == clipboard::POPUP {
        shell.borrow().surfaces.focus_component(name, "find_item", cx);
    }
    wake_loop();
}

/// A change on disk: redraw an open surface, open a new layer surface,
/// close a removed one. Popups re-open from their anchor.
fn apply_change(shell: &SharedShell, change: Change, cx: &mut App) {
    match change {
        Change::Applied { name, .. } => {
            history_refresh(shell);
            let Some(doc) = document(&shell.borrow(), &name) else { return };
            let open = shell.borrow().surfaces.is_open(&name);
            match (open, &doc.surface) {
                (true, _) => {
                    let (doc, feed) = {
                        let s = shell.borrow();
                        (drawn_now(&s, &doc), s.feed.clone())
                    };
                    shell.borrow_mut().surfaces.redraw(&doc, &feed, cx);
                    tracing::info!(document = %name, "redrawn");
                    if name == grounds::DOCUMENT {
                        grounds::redraw(shell, cx);
                    }
                }
                (false, SurfaceHeader::Layer { on_demand: false, .. }) => {
                    open_layer(shell, &doc, cx);
                    if name == grounds::DOCUMENT {
                        grounds::cover(shell, cx);
                    }
                }
                // An on-demand surface (the switcher, the OSD) waits for its hotkey, a popup for its anchor.
                (false, SurfaceHeader::Layer { on_demand: true, .. }) | (false, SurfaceHeader::Popup { .. }) | (false, SurfaceHeader::Window { .. }) => {
                    if let Some(line) = loaded_frame(false, &doc) {
                        println!("{line}");
                    }
                }
            }
        }
        Change::Removed { name, .. } => {
            close(shell, &name, cx);
            if name == grounds::DOCUMENT {
                grounds::cover(shell, cx);
            }
        }
        Change::Rejected { name, issues, .. } => tracing::warn!(document = %name, ?issues, "refused; the last good version stays"),
        // #EDE-235: every surface redraws in the new theme; a refused one
        // leaves the last good theme on screen.
        Change::ThemeApplied { id, .. } => {
            history_refresh(shell);
            let theme = shell_theme(shell.borrow().ui.lock().unwrap_or_else(|p| p.into_inner()).theme());
            shell.borrow_mut().surfaces.set_theme(theme, cx);
            tracing::info!(theme = %id, "theme applied");
        }
        Change::ThemeRejected { issues, .. } => tracing::warn!(?issues, "theme refused; the last good one stays"),
    }
}

/// The theme the shell's surfaces paint in: `base` (the ui directory's)
/// with the IDE's ground rule (no Sidebar fill), and the rail's glyphs in
/// its colours.
fn shell_theme(base: &eui_core::theme::ResolvedTheme) -> std::sync::Arc<eui_core::theme::ResolvedTheme> {
    let mut base = base.clone();
    // #AOS-15: with the person's accent.
    accent::over(&mut base, &accent::chosen());
    uicore_gpui::glyphs::set_palette(uicore_gpui::glyphs::Palette::of(&base));
    uicore_gpui::inline::theme(&base)
}

/// The frame line a change owes the supervisor without drawing (#EDE-110):
/// a closed popup or on-demand layer is loaded, not drawn, and loading it
/// proves the edit (one that breaks once opened crashes the shell, and
/// three crashes revert it). An open or opening surface reports its frame.
fn loaded_frame(open: bool, doc: &Document) -> Option<String> {
    let closed = !open && matches!(doc.surface, SurfaceHeader::Layer { on_demand: true, .. } | SurfaceHeader::Popup { .. } | SurfaceHeader::Window { .. });
    closed.then(|| FrameLine::line_for_digest(&doc.name, &doc.digest))
}

/// Pushes the feed into every open view.
fn refresh(shell: &SharedShell, cx: &mut App) {
    let feed = shell.borrow().feed.clone();
    shell.borrow().surfaces.feed_all(&feed, cx);
}

/// `/shell` from the model, then every view.
fn model_changed(shell: &SharedShell, cx: &mut App) {
    urgent_flash(shell, cx);
    {
        let mut s = shell.borrow_mut();
        let value = uicore_data::shell_feed(&s.model, &s.menu_apps, favourites_of(&s));
        let value = decorate_shell(&s, value);
        s.feed.set("/shell", value);
        // Told on the next beat, once the panel is drawn.
        s.buttons_due = 10;
        // #EDE-239: the taskbar's session area over the holder's sessions.
        let sessions = sessions_area::feed(&s.holder_feeds, popup_output_size(&s).0);
        s.feed.set("/sessions", sessions);
        // #EDE-266: the computer-use tray's steps come from the same feed.
        let tray = cu_tray_feed(&s);
        s.feed.set("/cuTray", tray);
        // #EDE-369: and the Agent spaces window's tiles.
        let window = agent_spaces_feed(&s);
        s.feed.set("/agentSpaces", window);
    }
    refresh(shell, cx);
}

/// #EDE-255: the urgent groups' clocks (a group turning urgent starts its
/// flash, an answered one forgets it), and a redraw every flash interval
/// while one still flashes.
fn urgent_flash(shell: &SharedShell, cx: &mut App) {
    let flashing = {
        let mut s = shell.borrow_mut();
        let urgent: Vec<String> = uicore_model::taskbar_buttons(&s.model).into_iter().filter(|b| b.urgent).map(|b| b.key).collect();
        s.urgent_since.retain(|key, _| urgent.contains(key));
        let now = Instant::now();
        for key in urgent {
            s.urgent_since.entry(key).or_insert(now);
        }
        let flash_for = Duration::from_millis(5 * uicore_model::TASKBAR_FLASH_MS);
        let flashing = !demo() && s.urgent_since.values().any(|t| t.elapsed() < flash_for);
        let start = flashing && !s.flash_ticking;
        s.flash_ticking |= start;
        start
    };
    if !flashing {
        return;
    }
    let shell = shell.clone();
    cx.spawn(async move |cx| {
        cx.background_executor().timer(Duration::from_millis(uicore_model::TASKBAR_FLASH_MS)).await;
        shell.borrow_mut().flash_ticking = false;
        let _ = cx.update(|cx| model_changed(&shell, cx));
    })
    .detach();
}

/// One event through the reducer, then `/shell` into every view.
fn dispatch(shell: &SharedShell, event: ShellEvent, cx: &mut App) {
    {
        let mut s = shell.borrow_mut();
        let before = s.model.start_menu.query.clone();
        s.model = reduce(&s.model, &event);
        // #EDE-92: an open, a close or new text = the first result again.
        let open = s.model.start_menu.open;
        s.menu_selection.follow(&event, &before, open);
    }
    model_changed(shell, cx);
}

/// The windows, each under its app's button, whatever it calls itself. A
/// team app open in the Exponential app is its own app, not Exponential.
fn windows_named(s: &Shell, list: &[ede_protocol::WindowInfo]) -> Vec<ede_protocol::WindowInfo> {
    let name = |w: &ede_protocol::WindowInfo| {
        let app = w.app_id.as_deref()?;
        let team_app = s.holder_windows.team_app(app, w.title.as_deref().unwrap_or_default());
        let team_app = team_app.and_then(|id| s.holder_apps.iter().find(|a| a.key() == id));
        Some(team_app.map_or_else(|| panel_id(s, app), |a| a.key().to_string()))
    };
    list.iter().map(|w| ede_protocol::WindowInfo { app_id: name(w), ..w.clone() }).collect()
}

/// What the Exponential app's windows hold, or which team apps there are,
/// changed: the windows go under their apps' buttons again.
fn windows_regroup(shell: &SharedShell, cx: &mut App) {
    let moved = {
        let mut s = shell.borrow_mut();
        let named = windows_named(&s, &s.windows);
        let events = uicore_data::window_events(&s.model, &s.windows, &named);
        for e in &events {
            s.model = reduce(&s.model, e);
        }
        !events.is_empty()
    };
    previews_refresh(shell);
    if moved {
        model_changed(shell, cx);
    }
}

/// `/windows` and the model from the compositor's list.
fn windows_changed(shell: &SharedShell, list: Vec<ede_protocol::WindowInfo>, workspaces: Vec<ede_protocol::WorkspaceInfo>, cx: &mut App) {
    let next = {
        let mut s = shell.borrow_mut();
        for e in uicore_data::workspace_events(&s.model, &workspaces) {
            s.model = reduce(&s.model, &e);
        }
        learn_x11_apps(&mut s, &list);
        let named = windows_named(&s, &list);
        for e in uicore_data::window_events(&s.model, &s.windows, &named) {
            s.model = reduce(&s.model, &e);
        }
        let active = s.model.workspaces.active;
        let feed = uicore_data::windows_feed(&list, active);
        s.feed.set("/windows", Value::Array(feed));
        for app in list.iter().filter_map(|w| w.app_id.as_deref()) {
            s.launches.mapped(app);
        }
        let next = s.focus_next.opened(list.iter().map(|w| (w.id.as_str(), w.app_id.as_deref())), Instant::now());
        s.windows = list;
        next
    };
    // #EDE-224: the hand-off's window, opened behind: forward now.
    if let Some(id) = next.and_then(|id| ede_protocol::WindowId::new(&id).ok()) {
        tracing::info!(window = %id, "the hand-off's window comes forward");
        with_ede(shell, |ede| ede.focus(id));
    }
    previews_refresh(shell);
    overlays_refresh(shell);
    composer_window(shell, cx);
    pages_reap(shell);
    agent_spaces_window(shell, cx);
    designer::expire(shell, cx);
    // A window closed or renamed under the switcher: its tiles follow, and
    // the last one gone closes it.
    if shell.borrow().surfaces.is_open("switcher") {
        if shell.borrow().model.alt_tab.shown {
            switcher_refresh(shell);
        } else {
            switcher_close(shell, cx);
        }
    }
    model_changed(shell, cx);
}

/// Every open layer document at the size its header asks for now (the
/// output changed): resized in place, never re-opened (#EDE-65:
/// after a VM window resize the taskbar kept its old width, centred, its
/// first button floating mid-bar, and the ground and sidebar kept theirs).
fn relayout(shell: &SharedShell, cx: &mut App) {
    let docs: Vec<Document> = {
        let s = shell.borrow();
        let names: Vec<String> = s.surfaces.open_names().map(String::from).collect();
        names.iter().filter_map(|n| document(&s, n)).filter(|d| matches!(d.surface, SurfaceHeader::Layer { .. })).collect()
    };
    for doc in docs {
        let (doc, feed) = {
            let s = shell.borrow();
            (relaid(&doc, header_for(&s, &doc)), s.feed.clone())
        };
        let Some(doc) = doc else { continue };
        shell.borrow_mut().surfaces.resize_layer(&doc, &feed, cx);
    }
}

/// An open layer document as [`relayout`] resizes it to `header`, `None`
/// when it has that size already.
fn relaid(doc: &Document, header: SurfaceHeader) -> Option<Document> {
    (header != doc.surface).then(|| as_drawn(doc, header))
}

/// Mint's click on a taskbar button: launch, or toggle the group's last
/// focused window (#EDE-254; previews show on hover only).
fn taskbar_press(shell: &SharedShell, key: &str, cx: &mut App) {
    let (press, app) = {
        let s = shell.borrow();
        (uicore_model::taskbar_press(&s.model, key), uicore_model::button_windows(&s.model, key).0)
    };
    // #AOS-28: a press ends the button's previews, shown or still waiting,
    // until the pointer comes back.
    shell.borrow_mut().previews_pressed = Some((key.to_string(), Instant::now()));
    if shell.borrow().model.taskbar.previews.is_some() {
        previews_set(shell, None, cx);
    }
    match press {
        TaskbarPress::Launch => launch_or_own(shell, &app, cx),
        TaskbarPress::Focus { id } => {
            if let Ok(id) = ede_protocol::WindowId::new(&id) {
                with_ede(shell, |ede| ede.focus(id));
            }
        }
        TaskbarPress::Minimize { id } => {
            if let Ok(id) = ede_protocol::WindowId::new(&id) {
                with_ede(shell, |ede| minimize(ede, id));
            }
        }
    }
}

/// #EDE-254: a row of a group's menu (`uicore_model::taskbar_menu`'s values)
/// on the group's last focused window, or the whole group.
fn taskbar_menu_pick(shell: &SharedShell, key: &str, value: &str, cx: &mut App) {
    let (last, group, app) = {
        let s = shell.borrow();
        let last = uicore_model::last_focused(&s.model, key).map(|w| w.id.clone());
        let (app, windows) = uicore_model::button_windows(&s.model, key);
        (last, windows.iter().map(|w| w.id.clone()).collect::<Vec<String>>(), app)
    };
    let app = app.as_str();
    let id = |s: &str| ede_protocol::WindowId::new(s).ok();
    let last_id = last.as_deref().and_then(id);
    match value {
        "about" => panel_menu(shell, "history", cx),
        "configure" => panel_menu(shell, "settings", cx),
        "minimize" => {
            if let Some(w) = last_id {
                with_ede(shell, |ede| minimize(ede, w));
            }
        }
        "restore" => {
            if let Some(w) = last_id {
                with_ede(shell, |ede| ede.focus(w));
            }
        }
        // #EDE-255: Visible on all workspaces / Only on this workspace.
        "stick" | "unstick" => {
            if let Some(w) = last_id {
                let action = if value == "stick" { ede_protocol::WindowAction::Stick } else { ede_protocol::WindowAction::Unstick };
                with_ede(shell, |ede| ede.window_action(w, action));
            }
        }
        "maximize" | "unmaximize" => {
            if let Some(w) = last_id {
                let action = if value == "maximize" { ede_protocol::WindowAction::Maximize } else { ede_protocol::WindowAction::Unmaximize };
                with_ede(shell, |ede| ede.window_action(w, action));
            }
        }
        "close" => {
            if let Some(w) = last_id {
                with_ede(shell, |ede| ede.close_window(w));
            }
        }
        // Cinnamon's Close all asks the app to quit: every window of the group.
        "close-all" | "close-others" => {
            for w in group.iter().filter(|w| value == "close-all" || Some(w.as_str()) != last.as_deref()).filter_map(|w| id(w.as_str())) {
                with_ede(shell, |ede| ede.close_window(w));
            }
        }
        _ => {
            if let Some(index) = value.strip_prefix("workspace:").and_then(|i| i.parse::<usize>().ok()) {
                if let Some(w) = last_id {
                    with_ede(shell, |ede| ede.move_to_workspace(w, index));
                }
            } else if let Some(index) = value.strip_prefix("monitor:").and_then(|i| i.parse::<usize>().ok()) {
                if let Some(w) = last_id {
                    move_to_output(shell, w, index);
                }
            } else if let Some(uri) = value.strip_prefix("recent:") {
                // Cinnamon opens the file with its type's default application.
                person_launch(shell, &format!("xdg-open '{}'", uri.replace('\'', "'\\''")));
            } else if let Some(action) = value.strip_prefix("action:") {
                let exec = app_entry(&shell.borrow(), app).and_then(|e| taskbar_menu::actions(&e.id).into_iter().find(|a| a.id == action)).map(|a| a.exec);
                match exec {
                    Some(exec) => person_launch(shell, &exec),
                    None => tracing::warn!(app, action, "no such desktop action"),
                }
            } else {
                tracing::warn!(value, "unknown taskbar menu entry");
            }
        }
    }
}

/// #EDE-254: Cinnamon's `move_to_monitor`: the window keeps its place
/// relative to the output's corner (pulled in to fit), a maximized one is
/// maximized again there; then it takes the focus.
fn move_to_output(shell: &SharedShell, window: ede_protocol::WindowId, index: usize) {
    let target = {
        let s = shell.borrow();
        let Some(info) = s.windows.iter().find(|w| w.id == window).cloned() else { return };
        let Some(to) = s.person_outputs.get(index).copied() else { return };
        let from = output_of(&s.person_outputs, &info).unwrap_or(to);
        let (x, y) = moved_into(from, to, (info.x, info.y, info.width, info.height));
        (x, y, info.maximized)
    };
    let (x, y, maximized) = target;
    with_ede(shell, |ede| ede.move_window(window.clone(), x, y));
    if maximized {
        with_ede(shell, |ede| ede.window_action(window.clone(), ede_protocol::WindowAction::Maximize));
    }
    with_ede(shell, |ede| ede.focus(window));
}

/// Where a window at `w` (x, y, width, height) on output `from` lands on
/// `to`: the same offset from the corner, kept on `to`.
fn moved_into(from: (i32, i32, i32, i32), to: (i32, i32, i32, i32), w: (i32, i32, i32, i32)) -> (i32, i32) {
    let dx = (w.0 - from.0).clamp(0, (to.2 - w.2).max(0));
    let dy = (w.1 - from.1).clamp(0, (to.3 - w.3).max(0));
    (to.0 + dx, to.1 + dy)
}

/// The hover previews of a group: `/previews` lists its windows with live
/// thumbnails while `app` is set.
fn previews_set(shell: &SharedShell, app: Option<String>, cx: &mut App) {
    dispatch(shell, ShellEvent::TaskbarPreviews { key: app }, cx);
    previews_refresh(shell);
    thumbnails_retarget(shell);
    refresh(shell, cx);
}

/// Longer than a hover waits for its previews.
const PREVIEWS_PRESSED: Duration = Duration::from_secs(1);

/// A previews Popover opened or closed: open shows its app's, closed hides
/// them unless another app's already show.
fn previews_changed(shell: &SharedShell, app: Option<String>, open: bool, cx: &mut App) {
    let current = shell.borrow().model.taskbar.previews.clone();
    // A menu that shows stays the only popup of the panel.
    if open && shell.borrow().model.taskbar.menu.is_some() {
        return;
    }
    if open && shell.borrow().previews_pressed.as_ref().is_some_and(|(key, at)| Some(key) == app.as_ref() && at.elapsed() < PREVIEWS_PRESSED) {
        return;
    }
    if let Some(next) = previews_after(&current, app, open) {
        previews_set(shell, next, cx);
    }
}

/// The previews after a Popover's change, `None` = as they are.
fn previews_after(current: &Option<String>, app: Option<String>, open: bool) -> Option<Option<String>> {
    if open {
        Some(app)
    } else if *current == app || app.is_none() {
        Some(None)
    } else {
        None
    }
}

fn previews_refresh(shell: &SharedShell) {
    let mut s = shell.borrow_mut();
    let value = {
        let s = &*s;
        let own_page = |title: &str| own_window_concept(s, title);
        previews_feed(&s.model, &s.holder_windows, own_page, |app| app_icon(s, app), |app| window_concept(s, app), |id| s.thumbnails.get(id).cloned().unwrap_or_default())
    };
    s.feed.set("/previews", value);
}

/// The hovered app's thumbnails (Cinnamon's grouped window list): each
/// window's title and icon over its picture. #EDE-237: an Exponential page
/// window wears its page's concept icon (`concept`, from the holder), any
/// other window its app's icon.
fn previews_feed(model: &ShellState, holder: &holder_windows::HolderWindows, own_page: impl Fn(&str) -> Option<&'static str>, icon: impl Fn(&str) -> String, concept: impl Fn(&str) -> Option<String>, thumbnail: impl Fn(&str) -> String) -> Value {
    let Some(key) = model.taskbar.previews.clone() else {
        return json!({"app": null, "windows": []});
    };
    // #EDE-276: the button's windows (ungrouped, its one window).
    let (app, shown) = uicore_model::button_windows(model, &key);
    let app_icon = icon(&app);
    let windows: Vec<Value> = shown
        .into_iter()
        .map(|w| {
            let page = holder.page(&w.app, &w.title);
            // #EDE-363: the shell's own page windows wear their page's icon too.
            let own = (w.app == pages::APP_ID).then(|| own_page(&w.title)).flatten().map(String::from).or_else(|| concept(&w.app));
            json!({
                "id": w.id,
                "title": w.title,
                "focused": w.focused,
                "minimized": w.minimized,
                "thumbnail": thumbnail(&w.id),
                "icon": app_icon,
                // A hidden Icon still names a concept.
                "page": page.is_some() || own.is_some(),
                "concept": own.or_else(|| page.map(|page| page.icon.clone())).unwrap_or_else(|| "nav-apps".to_string()),
                "team": page.and_then(|page| page.team.clone()),
            })
        })
        .collect();
    json!({"app": key, "windows": windows})
}

/// #EDE-360: Super+A, the taskbar's Assistant, the start menu's Assistant
/// and the Voice tray's Open chat: the Assistant's chat: the shell's own window over the
/// member's Assistant conversation (#EDE-306: the holder resolves it).
fn assistant_open(shell: &SharedShell, cx: &mut App) {
    chat_show(shell, assistant_chat::ASSISTANT_PAGE, cx);
}

/// THE sender avatar's side (transcript-grouping.json `layout.avatar`).
const SENDER_AVATAR: f32 = 32.0;

/// The sender avatar's disc: the exponential theme's dark `secondary`
/// (#ffffff0f, the IDE's `cx.theme().secondary`).
const AVATAR_DISC: u32 = 0xffffff0f;

/// #EDE-360: the chat's paging row's painted id and height (the IDE's
/// `chat_tab_transcript::PAGE_ROW`, `pt_2`).
const CHAT_PAGE_ROW: &str = "chat_row_host.page";
const CHAT_PAGE_HEIGHT: f32 = 8.0;

thread_local! {
    /// #EDE-360: the chat composer's literal props as `as_drawn` patches
    /// them (`chat_patch`); set by [`chat_changed`].
    static COMPOSER_PROPS: RefCell<Value> = const { RefCell::new(Value::Null) };
}

/// #EDE-360: the chat window on screen with `page`: a single instance (the
/// open one comes to the front, its page switched), a new one takes the
/// keyboard as it maps.
fn chat_show(shell: &SharedShell, page: &str, cx: &mut App) {
    settings_reap(shell);
    let moved = shell.borrow_mut().chat.show(page);
    if !shell.borrow().demo {
        let s = shell.borrow();
        let _ = s.chat_watch.send(Some(page.to_string()));
        if moved || s.chat.data.is_null() {
            assistant_chat::fetch(page.to_string(), s.chat_tx.clone());
        }
    }
    chat_changed(shell, cx);
    if shell.borrow().surfaces.is_open(assistant_chat::DOCUMENT) {
        let id = own_window(&shell.borrow(), assistant_chat::DOCUMENT);
        match id.and_then(|id| ede_protocol::WindowId::new(&id).ok()) {
            Some(id) => {
                with_ede(shell, |ede| ede.focus(id));
            }
            None => {
                shell.borrow().surfaces.activate(assistant_chat::DOCUMENT, cx);
            }
        }
        if moved {
            chat_seed_draft(shell, cx);
        }
        return;
    }
    {
        let mut s = shell.borrow_mut();
        let known: Vec<String> = s.windows.iter().map(|w| w.id.to_string()).collect();
        s.focus_next.arm(&[assistant_chat::APP_ID], known, Instant::now());
    }
    let draft = shell.borrow().chat.draft();
    shell.borrow_mut().feed.set("/chat/draft", json!(draft));
    open_on_demand(shell, assistant_chat::DOCUMENT, cx);
    shell.borrow_mut().feed.remove("/chat/draft");
    // #EXP-1780: the rows follow the newest one until the reader scrolls up.
    let view = shell.borrow().surfaces.region(assistant_chat::DOCUMENT).map(|r| r.view.clone());
    if let Some(view) = view {
        view.update(cx, uicore_gpui::follow_chat);
    }
    chat_title(shell, cx);
    refresh(shell, cx);
}

/// #EDE-360: the window's title is the chat's (the taskbar names it).
fn chat_title(shell: &SharedShell, cx: &mut App) {
    let title = shell.borrow().chat.data["input"]["title"].as_str().filter(|t| !t.is_empty()).unwrap_or("Assistant").to_string();
    shell.borrow().surfaces.set_title(assistant_chat::DOCUMENT, &title, cx);
}

/// #EDE-360: `/chatting` from the chat's page now; the composer's literal
/// props (placeholder, busy) redraw the document only when they change.
fn chat_changed(shell: &SharedShell, cx: &mut App) {
    let chatting = shell.borrow().chat.chatting(now_ms());
    let composer = &chatting["composer"];
    let props = json!({"placeholder": composer["placeholder"], "busy": composer["busy"]});
    shell.borrow_mut().feed.set("/chatting", chatting);
    let redraw = shell.borrow().chat_composer != props;
    if redraw {
        shell.borrow_mut().chat_composer = props.clone();
        COMPOSER_PROPS.with(|kept| *kept.borrow_mut() = props);
    }
    if !shell.borrow().surfaces.is_open(assistant_chat::DOCUMENT) {
        return;
    }
    if redraw {
        // Bound first: the scrutinee's borrow would live through the block
        // (edition 2021) and the redraw's `borrow_mut` panicked (#EDE-362).
        let doc = document(&shell.borrow(), assistant_chat::DOCUMENT);
        if let Some(doc) = doc {
            let (doc, feed) = {
                let s = shell.borrow();
                (drawn_now(&s, &doc), s.feed.clone())
            };
            // The document's own `$/chat/draft = ""` would empty the
            // composer: the draft rides the redraw (#EDE-302).
            let mut feed = feed;
            feed.set("/chat/draft", json!(shell.borrow().chat.draft()));
            shell.borrow_mut().surfaces.redraw(&doc, &feed, cx);
        }
    }
    chat_title(shell, cx);
    refresh(shell, cx);
}

/// #EDE-360: the composer shows the page's draft (a page switched, a
/// send), written into the view alone: `/chat/draft` is never in the feed,
/// so no refresh ever writes over what the person types.
fn chat_seed_draft(shell: &SharedShell, cx: &mut App) {
    let draft = shell.borrow().chat.draft();
    let view = shell.borrow().surfaces.region(assistant_chat::DOCUMENT).map(|r| r.view.clone());
    if let Some(view) = view {
        view.update(cx, |v, cx| {
            let _ = v.set_data("/chat/draft", Some(json!(draft)), cx);
        });
    }
}

/// The chat model's composer props into the document's literals (genUI
/// binds only a Composer's value).
fn chat_patch(props: &Value, doc: &mut Document) {
    for prop in ["placeholder", "busy"] {
        if let Some(value) = props.get(prop).filter(|v| !v.is_null()) {
            uicore_gpui::inline::set_prop(doc, "chat_composer", prop, value.clone());
        }
    }
}

/// #EDE-360: one press of the chat document.
fn chat_press(shell: &SharedShell, press: assistant_chat::Press, cx: &mut App) {
    use assistant_chat::Press;
    let page = shell.borrow().chat.page.clone();
    let demo = shell.borrow().demo;
    let act = |name: &str, context: Value| {
        if !demo {
            assistant_chat::act(&page, name, context);
        }
    };
    match press {
        // #EDE-302/#EDE-354: the draft is kept, nothing re-renders.
        Press::Draft { text } => {
            shell.borrow_mut().chat.drafts.insert(page.clone(), text);
        }
        Press::Send { text } => {
            if text.trim().is_empty() {
                return;
            }
            act("send", json!({"text": text}));
            shell.borrow_mut().chat.sent(&text, now_ms());
            chat_seed_draft(shell, cx);
            chat_changed(shell, cx);
        }
        Press::Stop => act("stop", json!({})),
        Press::New => {
            if page == assistant_chat::ASSISTANT_PAGE {
                act("new", json!({}));
            } else {
                chat_show(shell, assistant_chat::ASSISTANT_PAGE, cx);
            }
        }
        Press::Answer { message_id, answer } => act("answer", json!({"messageId": message_id, "answer": answer})),
        // A card's or a relay's session: its transcript in the same window.
        Press::Open { session_id } => chat_show(shell, &assistant_chat::chat_page(&session_id), cx),
        Press::Pick => {}
    }
}

/// #EDE-360: the transcript's top painted (the paging row): one window
/// step older, once per window.
fn chat_earlier(shell: &SharedShell) {
    let (page, asked, more, demo) = {
        let s = shell.borrow();
        (s.chat.page.clone(), s.chat.earlier_asked, s.chat.more(), s.demo)
    };
    if asked || !more || demo {
        return;
    }
    shell.borrow_mut().chat.earlier_asked = true;
    assistant_chat::act(&page, "earlier", json!({}));
}

/// #EDE-360: a chat card's Embed bubbles its inner event (lane Q:
/// `{name, context, userMessage?}` over the row's `{action: card,
/// messageId}`) to the page's holder.
fn chat_card(shell: &SharedShell, context: Value) {
    if shell.borrow().demo {
        return;
    }
    let page = shell.borrow().chat.page.clone();
    assistant_chat::act(&page, "card", context);
}

fn demo() -> bool {
    std::env::var_os("EDE_SHELL_DEMO").is_some_and(|v| !v.is_empty() && v != "0")
}

/// #EDE-65: New issue. #EDE-361: on the login it is the shell's own New
/// composer on its Issue tab (no app window); #EXP-2782: on a Local desktop
/// the app's new issue on its board.
fn new_issue(shell: &SharedShell, cx: &mut App) {
    if !on_local(shell) {
        composer_show(shell, Some(composer::ISSUE_TAB), cx);
        return;
    }
    // #EDE-65 J3: a Local desktop's team id IS its desktop id, so the app opens the new issue there.
    let link = accounts::new_issue_deep_link(shell.borrow().model.local.open.as_deref());
    hand_off(shell, &link, cx);
}

/// #EDE-355: the panel's `+`: THE New composer (new-composer.json).
/// #EDE-361: the shell's own dialog over the holder's page; a Local desktop
/// (its own store) keeps the app's, floating in its window.
fn new_composer(shell: &SharedShell, cx: &mut App) {
    if !on_local(shell) {
        composer_show(shell, None, cx);
        return;
    }
    hand_off(shell, &accounts::new_composer_deep_link(), cx);
}

/// #EDE-361: the New composer dialog on screen (a single instance: an open
/// one comes to the front), on `tab` (`None` = the composer's default).
fn composer_show(shell: &SharedShell, tab: Option<&str>, cx: &mut App) {
    settings_reap(shell);
    let following = shell.borrow().composer_doc.borrow().key.is_some();
    {
        let mut s = shell.borrow_mut();
        s.composer_sent = false;
        s.composer_shown = true;
        s.composer_open = Some(tab.map(String::from));
    }
    composer_feed(shell, true);
    // The page is in already: it takes the opener's tab now.
    if following && !shell.borrow().composer_doc.borrow().doc.is_null() {
        composer_send_open(shell);
    }
    if shell.borrow().surfaces.is_open(composer::DOCUMENT) {
        let id = own_window(&shell.borrow(), composer::DOCUMENT);
        match id.and_then(|id| ede_protocol::WindowId::new(&id).ok()) {
            Some(id) => {
                with_ede(shell, |ede| ede.focus(id));
            }
            None => {
                shell.borrow().surfaces.activate(composer::DOCUMENT, cx);
            }
        }
        return;
    }
    {
        let mut s = shell.borrow_mut();
        let known: Vec<String> = s.windows.iter().map(|w| w.id.to_string()).collect();
        s.focus_next.arm(&[COMPOSER_APP_ID], known, Instant::now());
    }
    open_on_demand(shell, composer::DOCUMENT, cx);
    refresh(shell, cx);
}

/// The composer window's app id (composer.express; #EDE-363: the shared
/// one of the shell's Exponential windows).
const COMPOSER_APP_ID: &str = pages::APP_ID;

/// The composer window's title (composer.express).
const COMPOSER_TITLE: &str = "New";

/// #EDE-363: the title a shell-drawn Exponential window carries now (they
/// share one app id: the title tells them apart).
fn own_window_title(shell: &Shell, name: &str) -> String {
    if name == assistant_chat::DOCUMENT {
        return shell.chat.data["input"]["title"].as_str().filter(|t| !t.is_empty()).unwrap_or("Assistant").to_string();
    }
    if name == composer::DOCUMENT {
        return COMPOSER_TITLE.to_string();
    }
    let doc = shell.page_docs.borrow().get(name).map(|page| page.borrow().doc.clone()).unwrap_or(Value::Null);
    pages::title(name, &doc)
}

/// #EDE-363: the compositor's window of the shell's Exponential window
/// `name` (its app id and title).
fn own_window(shell: &Shell, name: &str) -> Option<String> {
    let title = own_window_title(shell, name);
    shell.model.windows.iter().find(|w| w.app == pages::APP_ID && w.title == title).map(|w| w.id.clone())
}

/// #EDE-363: the concept icon of a shell-drawn Exponential window titled
/// `title` (its taskbar thumbnail).
fn own_window_concept(shell: &Shell, title: &str) -> Option<&'static str> {
    if own_window_title(shell, assistant_chat::DOCUMENT) == title && shell.surfaces.is_open(assistant_chat::DOCUMENT) {
        return Some("action-chat");
    }
    if title == COMPOSER_TITLE && shell.surfaces.is_open(composer::DOCUMENT) {
        return Some("nav-create-issue");
    }
    shell.page_docs.borrow().iter().find(|(name, page)| pages::title(name, &page.borrow().doc) == title).map(|(name, _)| pages::concept(name))
}

/// #EDE-361: the holder's page followed while the dialog shows.
fn composer_feed(shell: &SharedShell, follow: bool) {
    let (doc, tx) = (shell.borrow().composer_doc.clone(), shell.borrow().holder_doc_tx.clone());
    let ready = {
        let mut doc = doc.borrow_mut();
        doc.follow(follow.then(|| composer::PAGE.to_string()), &tx);
        doc.feed()["ready"].clone()
    };
    shell.borrow_mut().feed.set("/composerDoc", json!({"ready": ready}));
}

/// #EDE-361: the opener's `open {tab}` (the page restores its draft, the
/// view takes the text as it is).
fn composer_send_open(shell: &SharedShell) {
    let Some(tab) = shell.borrow_mut().composer_open.take() else { return };
    if demo() {
        return;
    }
    holder_docs::send_action(composer::PAGE.to_string(), "open", composer::open_payload(tab.as_deref()));
}

/// #EDE-361: the composer's page landed: the opener's tab goes in, a failed
/// write toasts, a finished send closes the dialog onto what it made.
fn composer_landed(shell: &SharedShell, key: &str, doc: Value, cx: &mut App) {
    let shared = shell.borrow().composer_doc.clone();
    let asks = shared.borrow_mut().landed(key, doc);
    composer_send_open(shell);
    if let Some((title, detail)) = asks.toast {
        toast(shell, &title, &detail, cx);
    }
    let ready = shared.borrow().feed()["ready"].clone();
    shell.borrow_mut().feed.set("/composerDoc", json!({"ready": ready}));
    if let Some(go) = asks.go {
        shell.borrow_mut().composer_sent = true;
        close(shell, composer::DOCUMENT, cx);
        composer_closed(shell, cx);
        match composer::then(&go) {
            composer::Then::Chat(page) => chat_show(shell, &page, cx),
            composer::Then::Issue(identifier) => issue_open(shell, None, &identifier, cx),
            composer::Then::Close => {}
        }
        return;
    }
    let view = shell.borrow().surfaces.region(composer::DOCUMENT).map(|r| r.view.clone());
    if let Some(view) = view {
        uicore_gpui::inline::host_leaf_resized(&view, composer::LEAF, cx);
    }
    refresh(shell, cx);
}

/// #EDE-361: the dialog went (its frame, Escape, a send): the page writes
/// its draft now and is no longer followed; content kept = Draft saved.
fn composer_closed(shell: &SharedShell, cx: &mut App) {
    if !std::mem::replace(&mut shell.borrow_mut().composer_shown, false) {
        return;
    }
    let (doc, sent) = (shell.borrow().composer_doc.borrow().doc.clone(), shell.borrow().composer_sent);
    shell.borrow_mut().composer_open = None;
    if !demo() && !doc.is_null() {
        holder_docs::send_action(composer::PAGE.to_string(), "close", json!({}));
    }
    composer_feed(shell, false);
    if composer::saved_toast(&doc, sent) {
        toast(shell, &domain::new_composer::NEW_COMPOSER.copy.draft_saved, "", cx);
    }
}

/// #EDE-361: the window list moved: the dialog closed from its frame or by
/// Escape.
fn composer_window(shell: &SharedShell, cx: &mut App) {
    let gone = {
        let s = shell.borrow();
        s.composer_shown && !s.surfaces.is_open(composer::DOCUMENT)
    };
    if gone {
        composer_closed(shell, cx);
    }
}

/// #EDE-363: THE link router's entry: an `exponential://` link or a page
/// key (a start menu row, a holder page's `go`, #EDE-362's rows) opens the
/// shell's own window for it where one is ported, else the Exponential
/// app's (`link_router`).
fn link_open(shell: &SharedShell, link: &str, cx: &mut App) {
    let route = if link.contains("://") { link_router::route_link(link) } else { link_router::route_page(link) };
    tracing::info!(?route, "link");
    route_open(shell, link, route, cx);
}

fn route_open(shell: &SharedShell, link: &str, route: link_router::Route, cx: &mut App) {
    use link_router::Route;
    // A Local desktop keeps its own store: its issues and New stay the app's.
    let local = on_local(shell);
    match route {
        Route::Composer(tab) if !local => composer_show(shell, tab, cx),
        Route::Issue(id) if !local => page_show(shell, &link_router::issue_key(&id), cx),
        Route::Board(id) if !local => page_show(shell, &link_router::board_key(&id), cx),
        Route::Composer(_) => hand_off(shell, link, cx),
        Route::Issue(id) => hand_off(shell, &issues::issue_deep_link(&id), cx),
        Route::Chat(page) => chat_show(shell, &page, cx),
        Route::Settings(page) => settings_open_page(shell, &page, cx),
        // As on master: a link is the app's to resolve (a slug too), a
        // page key goes the holder's way below.
        Route::Board(_) if link.contains("://") => hand_off(shell, link, cx),
        Route::Board(id) => {
            let token = start_menu_token(shell);
            holder_back_from_local(shell, cx);
            holder_page_open(shell, link_router::board_key(&id), token, cx);
        }
        // #EDE-362: the Chats list and Needs you are the shell's own windows.
        Route::Holder(key) if !local && pages::base_document(&key).is_some() => page_show(shell, &key, cx),
        // A team app's page in the menu is that app: the shell's window of
        // one it runs, the reason one can't open.
        Route::Holder(key) if app_is_the_shells(shell, &key) => launch_or_own(shell, key.trim_start_matches("app:"), cx),
        Route::Holder(key) => {
            let token = start_menu_token(shell);
            // #EDE-258: a Local desktop's holder goes back to the account first.
            holder_back_from_local(shell, cx);
            holder_page_open(shell, key, token, cx);
        }
        Route::App(url) => hand_off(shell, &url, cx),
    }
}

/// Is the holder's page `key` an app that [`launch_or_own`] doesn't open there?
fn app_is_the_shells(shell: &SharedShell, key: &str) -> bool {
    let running = widgets::engines(shell);
    let s = shell.borrow();
    key.strip_prefix("app:").is_some_and(|app| running.iter().any(|e| e.borrow().has(app)) || s.holder_apps.iter().any(|a| a.is(app) && a.outdated()))
}

/// #EDE-363: the page window `key` (`issue:<identifier>`, `board:<id>`) on
/// screen: an open one comes to the front (restored when minimized), else
/// it opens over the holder's page of that key.
fn page_show(shell: &SharedShell, key: &str, cx: &mut App) {
    if pages::base_document(key).is_none() {
        return;
    }
    settings_reap(shell);
    if shell.borrow().surfaces.is_open(key) {
        page_focus(shell, key, cx);
        return;
    }
    let (page, tx) = {
        let s = shell.borrow();
        let page = s.page_docs.borrow_mut().entry(key.to_string()).or_default().clone();
        (page, s.holder_doc_tx.clone())
    };
    say_no_chooser(shell, &page);
    page.borrow_mut().follow(Some(key.to_string()), &tx);
    {
        let mut s = shell.borrow_mut();
        let known: Vec<String> = s.windows.iter().map(|w| w.id.to_string()).collect();
        s.focus_next.arm(&[pages::APP_ID], known, Instant::now());
    }
    open_on_demand(shell, key, cx);
    refresh(shell, cx);
}

/// #EDE-363: an open page window to the front (by its title among the page
/// windows; the compositor restores a minimized one).
fn page_focus(shell: &SharedShell, key: &str, cx: &mut App) {
    let id = own_window(&shell.borrow(), key);
    match id.and_then(|id| ede_protocol::WindowId::new(&id).ok()) {
        Some(id) => {
            with_ede(shell, |ede| ede.focus(id));
        }
        None => {
            shell.borrow().surfaces.activate(key, cx);
        }
    }
}

/// #EDE-363: a page window's holder page landed: its title and Skeleton
/// follow, a failed write toasts, a row's press opens where it goes.
fn page_landed(shell: &SharedShell, key: &str, doc: Value, cx: &mut App) {
    let Some(page) = shell.borrow().page_docs.borrow().get(key).cloned() else { return };
    let before = {
        let page = page.borrow();
        (page.doc.is_object(), pages::title(key, &page.doc))
    };
    let asks = page.borrow_mut().landed(key, doc);
    let after = {
        let page = page.borrow();
        (page.doc.is_object(), pages::title(key, &page.doc))
    };
    if let Some((title, detail)) = asks.toast {
        toast(shell, &title, &detail, cx);
    }
    if before.0 != after.0 {
        let drawn = {
            let s = shell.borrow();
            document(&s, key).map(|doc| (drawn_now(&s, &doc), s.feed.clone()))
        };
        if let Some((doc, feed)) = drawn {
            shell.borrow_mut().surfaces.redraw(&doc, &feed, cx);
        }
    }
    if before.1 != after.1 {
        shell.borrow().surfaces.set_title(key, &after.1, cx);
        previews_refresh(shell);
    }
    let view = shell.borrow().surfaces.region(key).map(|r| r.view.clone());
    if let Some(view) = view {
        uicore_gpui::inline::host_leaf_resized(&view, pages::LEAF, cx);
    }
    if let Some(go) = asks.go {
        // #EDE-362: an agent row nobody talked to yet (the Chats list) is
        // the New composer on that agent.
        match go.strip_prefix("new:").filter(|tab| tab.strip_prefix("agent:").is_some_and(|id| !id.is_empty())) {
            Some(tab) => composer_show(shell, Some(tab), cx),
            None => link_open(shell, &go, cx),
        }
    }
    refresh(shell, cx);
}

/// #EDE-363: page windows closed from their frame follow no page any more.
fn pages_reap(shell: &SharedShell) {
    let gone: Vec<(String, holder_docs::Shared)> = {
        let s = shell.borrow();
        let docs = s.page_docs.borrow();
        docs.iter().filter(|(name, _)| !s.surfaces.is_open(name)).map(|(name, page)| (name.clone(), page.clone())).collect()
    };
    if gone.is_empty() {
        return;
    }
    let tx = shell.borrow().holder_doc_tx.clone();
    for (name, page) in gone {
        page.borrow_mut().follow(None, &tx);
        shell.borrow().page_docs.borrow_mut().remove(&name);
    }
}

/// A deep link to the running Exponential holder (its session bus, else its
/// single-instance socket); #AOS-53: never a new AppImage.
fn hand_off(shell: &SharedShell, url: &str, cx: &mut App) {
    if demo() {
        tracing::info!(url, "hand-off (demo: not sent)");
        return;
    }
    if open_in_holder(shell, Some(url)) {
        tracing::info!(url, "handed to the Exponential app over the session bus");
        return;
    }
    if accounts::ide_send(url) {
        tracing::info!(url, "handed to the Exponential app");
        bring_forward(shell, &EXPONENTIAL_APPS);
        return;
    }
    // #AOS-53: nothing on arcOS starts the AppImage.
    holder_down(shell, url, cx);
}

/// #AOS-53: a hand-off with no holder running: the failed action's toast
/// (feedback-states.json), never a silent press.
fn holder_down(shell: &SharedShell, link: &str, cx: &mut App) {
    tracing::warn!(link, "no Exponential holder to hand off to");
    failed_action(shell, "open", "it in Exponential", "Exponential is not running.", cx);
}

/// A file chooser `page` asks for that does not open is the failed action's toast.
fn say_no_chooser(shell: &SharedShell, page: &holder_docs::Shared) {
    let shell = Rc::downgrade(shell);
    page.borrow_mut().no_chooser = Some(Rc::new(move |why, cx| {
        if let Some(shell) = shell.upgrade() {
            failed_action(&shell, "open", "the file chooser", why, cx);
        }
    }));
}

/// A page of the holder's in its own window; none opening is the failed
/// action's toast, never a silent press.
fn holder_page_open(shell: &SharedShell, key: String, token: Option<String>, cx: &mut App) {
    let opened = holder_feeds::open_page(key, token);
    let shell = shell.clone();
    cx.spawn(async move |cx| {
        if let Ok(Err(why)) = opened.recv_async().await {
            let _ = cx.update(|cx| failed_action(&shell, "open", "it in Exponential", &why, cx));
        }
    })
    .detach();
}

/// #EDE-227: `link` (none: a window) opens in the login's holder over the
/// session bus, with a launch token of the person's press, so the window it
/// lands in comes to the front (xdg-activation); false = no holder serves
/// the bus.
fn open_in_holder(shell: &SharedShell, link: Option<&str>) -> bool {
    use api::bus::{Reply, Request};
    if !api::bus::socket_path(&api::default_data_dir()).exists() {
        return false;
    }
    let activation_token = with_ede(shell, |ede| ede.launch_token());
    let reply = accounts::holder_call(&Request::Open { link: link.map(String::from), activation_token });
    matches!(reply, Some(Reply::Done))
}

/// Is a Local desktop open (#EXP-2782: else the login)?
fn on_local(shell: &SharedShell) -> bool {
    shell.borrow().model.local.open.is_some()
}

/// A failed action the person just took (feedback-states.json `errors`):
/// the toast `Couldn't <verb> <thing>` with the server's message, as one of
/// the shell's own notifications (the IDE's toast on this desktop).
fn failed_action(shell: &SharedShell, verb: &str, thing: &str, message: &str, cx: &mut App) {
    tracing::warn!("{verb} {thing}: {message}");
    notification_push(shell, failed_toast(verb, thing, message, now_ms()), cx);
}

/// #EDE-182: a Date & Time change through timedated, off the main loop
/// (polkit's prompt may stay open as long as the person takes); then the
/// page as the machine has it, and a refusal (a cancelled prompt, the wrong
/// password) as the failed action's toast.
fn settings_time(shell: &SharedShell, change: settings_pages::TimeChange, cx: &mut App) {
    if shell.borrow().time_changes.contains(&change) {
        return;
    }
    shell.borrow_mut().time_changes.push(change.clone());
    // The feed follows the person's flip while timedated decides, so the
    // page a refusal brings back moves the control back.
    let flipped = shell.borrow().feed.get("/pages").cloned().map(|mut pages| {
        pages["datetime"] = change.applied(pages["datetime"].take());
        pages
    });
    if let Some(pages) = flipped {
        shell.borrow_mut().feed.set("/pages", pages);
        refresh(shell, cx);
    }
    let shell = shell.clone();
    cx.spawn(async move |cx| {
        let asked = change.clone();
        let (applied, pages) = blocking::unblock(move || settings_pages::apply_time_on_system_bus(&asked)).await;
        cx.update(|cx| {
            shell.borrow_mut().time_changes.retain(|c| *c != change);
            shell.borrow_mut().feed.set("/pages", pages);
            refresh(&shell, cx);
            if let Some(toast) = time_toast(&change, &applied, now_ms()) {
                notification_push(&shell, toast, cx);
            }
        });
    })
    .detach();
}

/// [`settings_time`]'s toast: `None` when timedated took the change.
fn time_toast(change: &settings_pages::TimeChange, applied: &Result<(), String>, received_ms: i64) -> Option<dbus::Notification> {
    let message = applied.as_ref().err()?;
    tracing::warn!("datetime {change:?}: {message}");
    let (verb, thing) = change.failed();
    Some(failed_toast(verb, thing, message, received_ms))
}

/// A page's service action (#EDE-13), off the main loop: a daemon round
/// trip, and polkit may ask the person for as long as its prompt is open
/// (#EDE-182); a failure is the failed action's toast.
fn service_call(shell: &SharedShell, domain: String, action: String, args: Value, cx: &mut App) {
    let shell = shell.clone();
    cx.spawn(async move |cx| {
        // #AOS-60: apt takes minutes; the pressed button shows it
        // (`/updating`). In the task: the press still holds the page's window,
        // and a refresh from there never reaches it.
        let updates = domain == "updates";
        if updates {
            shell.borrow_mut().feed.set("/updating", json!(action));
            cx.update(|cx| refresh(&shell, cx));
        }
        let call = json!({"op": "call", "domain": domain, "action": action, "args": args});
        let result = blocking::unblock(move || control::services().and_then(|mut c| c.call(call))).await;
        if updates {
            shell.borrow_mut().feed.set("/updating", json!(""));
            cx.update(|cx| refresh(&shell, cx));
        }
        match result {
            Ok(v) => tracing::info!(%domain, %action, result = %v, "service"),
            Err(e) => {
                let (verb, thing) = settings_pages::service_failed(&domain, &action, &args);
                cx.update(|cx| failed_action(&shell, &verb, &thing, &e, cx));
            }
        }
    })
    .detach();
}

/// The start menu's power rows through logind, off the main loop (#EDE-182:
/// polkit may ask); a refusal toasts as the Power page's does.
fn power(shell: &SharedShell, action: String, cx: &mut App) {
    let shell = shell.clone();
    cx.spawn(async move |cx| {
        let asked = action.clone();
        if let Err(e) = blocking::unblock(move || system::power(&asked)).await {
            let (verb, thing) = settings_pages::service_failed("power", &action, &json!({}));
            cx.update(|cx| failed_action(&shell, &verb, &thing, &e, cx));
        }
    })
    .detach();
}

/// A toast of the shell's own (`summary`, `body` may be empty).
fn toast(shell: &SharedShell, summary: &str, body: &str, cx: &mut App) {
    tracing::warn!("{summary} {body}");
    shell.borrow_mut().notifications.push(own_toast(summary.to_string(), body.to_string(), now_ms()));
    notifications_changed(shell, cx);
}

/// The shell's own ids count down from the top, clear of the bus's.
static OWN_NOTIFICATION: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(u32::MAX);

/// [`failed_action`]'s toast.
fn failed_toast(verb: &str, thing: &str, message: &str, received_ms: i64) -> dbus::Notification {
    own_toast(domain::action_error::title(verb, thing), domain::action_error::description_of(message).unwrap_or_default(), received_ms)
}

fn own_toast(summary: String, body: String, received_ms: i64) -> dbus::Notification {
    dbus::Notification {
        id: OWN_NOTIFICATION.fetch_sub(1, std::sync::atomic::Ordering::SeqCst),
        app: "Exponential".into(),
        summary,
        body,
        icon: String::new(),
        actions: Vec::new(),
        resident: false,
        urgency: 1,
        expires_at: Some(Instant::now() + INBOX_TOAST),
        at: clock::time(),
        received_ms,
    }
}

/// The start menu: the popup document `start-menu` (or the older `menu`),
/// with a fresh search every time.
fn start_menu_toggle(shell: &SharedShell, cx: &mut App) {
    let name = if document(&shell.borrow(), "start-menu").is_some() { "start-menu" } else { "menu" };
    let was_open = shell.borrow().surfaces.is_open(name);
    if was_open {
        close(shell, name, cx);
        dispatch(shell, ShellEvent::StartMenuClose, cx);
        return;
    }
    let started = std::time::Instant::now();
    {
        let mut s = shell.borrow_mut();
        let filtered = apps::filter(&s.apps, "");
        s.feed.set("/query", json!(""));
        s.feed.set("/apps", Value::Array(filtered));
    }
    dispatch(shell, ShellEvent::StartMenuOpen, cx);
    issues_reindex(shell, cx);
    menu_files_read(shell, cx);
    widgets::menu_opening(shell, cx);
    toggle_popup(shell, name, cx);
    refresh(shell, cx);
    shell.borrow().surfaces.focus_component(name, "search", cx);
    // #EDE-258: the menu is built from the feeds it already has (< 100 ms).
    tracing::info!(ms = started.elapsed().as_secs_f64() * 1000.0, "start menu opened");
}

/// #AOS-50: the places and files of the menu, read again as it opens.
fn menu_files_read(shell: &SharedShell, cx: &mut App) {
    if shell.borrow().demo {
        return;
    }
    let shell = shell.clone();
    cx.spawn(async move |cx| {
        let files = blocking::unblock(menu_files::read).await;
        shell.borrow_mut().menu_files = Arc::new(files);
        cx.update(|cx| model_changed(&shell, cx));
    })
    .detach();
}

/// #EDE-92, #EDE-258: an arrow pressed in `window`: in the start menu it
/// moves the keyboard's place (a category, a row, the column) and the key
/// is the menu's; anywhere else, or when the menu has nothing for it (Left
/// and Right while the box has text: its caret), it is not.
fn start_menu_step(shell: &SharedShell, window: gpui::AnyWindowHandle, key: start_menu::Key, cx: &mut App) -> bool {
    let moved = {
        let Ok(mut s) = shell.try_borrow_mut() else { return false };
        let Some(name) = ["start-menu", "menu"].into_iter().find(|name| s.surfaces.region(name).is_some_and(|r| gpui::AnyWindowHandle::from(r.handle) == window)) else { return false };
        let Some(nav) = s.feed.get("/shell").map(|shell| shell["startMenu"]["nav"].clone()) else { return false };
        let query = s.model.start_menu.query.clone();
        let Some(moved) = s.menu_selection.key(&nav, &query, key) else { return false };
        (name, moved)
    };
    // The key is still being dispatched in that window: its view redraws after it.
    let shell = shell.clone();
    cx.defer(move |cx| {
        let (name, moved) = moved;
        match moved {
            start_menu::Moved::Category(category) => {
                dispatch(&shell, ShellEvent::StartMenuCategory { category }, cx);
                shell.borrow().surfaces.reveal_top(name, "rows_scroll", cx);
                let at = shell.borrow().feed.get("/shell").and_then(|v| v["startMenu"]["nav"]["categories"].as_array().and_then(|c| c.iter().position(|c| c["selected"] == true)));
                if let Some(at) = at {
                    shell.borrow().surfaces.reveal_row(name, "categories_scroll", "categories", at, cx);
                }
            }
            start_menu::Moved::Line(line) => {
                model_changed(&shell, cx);
                match line {
                    // #EDE-133: the first row = the results' top, its group heading included.
                    Some(0) => {
                        shell.borrow().surfaces.reveal_top(name, "rows_scroll", cx);
                    }
                    Some(line) => {
                        shell.borrow().surfaces.reveal_row(name, "rows_scroll", "rows", line, cx);
                    }
                    None => {}
                }
            }
        }
    });
    true
}

/// #EDE-258: Enter in the search box: the selected row or place opens; on a
/// category the keyboard goes into its contents.
fn start_menu_activate(shell: &SharedShell, cx: &mut App) -> Option<Value> {
    let (activation, nav) = {
        let s = shell.borrow();
        let nav = s.feed.get("/shell").map(|v| v["startMenu"]["nav"].clone())?;
        (s.menu_selection.activation(&nav, &s.model.start_menu.query)?, nav)
    };
    match activation {
        start_menu::Activation::Target(target) => Some(target),
        start_menu::Activation::Contents => {
            let entered = shell.borrow_mut().menu_selection.enter_contents(&nav);
            if entered {
                model_changed(shell, cx);
            }
            None
        }
    }
}

/// An app's row: the shell's own call.
fn start_menu_launch(app: &str, event: &FunctionCallEvent) -> (FunctionCallEvent, Caller) {
    (FunctionCallEvent { name: "ede_launch".into(), args: json!({"app": app}), ..event.clone() }, Caller::Shell)
}

impl Host {
    /// #EDE-258: a row's target: an app launches as a press on it in the
    /// menu did (`ede_launch`); the rest is [`start_menu_open`].
    fn start_menu_open(&self, target: Value, event: &FunctionCallEvent, cx: &mut App) {
        if let Some(app) = target["app"].as_str() {
            let (launch, caller) = start_menu_launch(app, event);
            self.call(&launch, caller, cx);
            close(&self.shell, "start-menu", cx);
            dispatch(&self.shell, ShellEvent::StartMenuClose, cx);
            return;
        }
        start_menu_open(&self.shell, target, cx);
    }
}

/// #EDE-258: a row of the menu opens, and the menu closes: a page as its own
/// window through the holder's focus-or-open, an app, a Settings module, an
/// issue, a Local desktop's board.
fn start_menu_open(shell: &SharedShell, target: Value, cx: &mut App) {
    let text = |key: &str| target[key].as_str().map(String::from);
    if let Some(page) = text("settings") {
        settings_open_page(shell, &page, cx);
    } else if let Some(uri) = text("file") {
        close(shell, "start-menu", cx);
        dispatch(shell, ShellEvent::StartMenuClose, cx);
        person_launch(shell, &format!("xdg-open {}", desktop_files::quoted(&uri)));
    } else if text("page").as_deref() == Some(assistant_chat::ASSISTANT_PAGE) {
        // #EDE-360: the Assistant is the shell's own chat window.
        close(shell, "start-menu", cx);
        dispatch(shell, ShellEvent::StartMenuClose, cx);
        assistant_open(shell, cx);
    } else if let Some(key) = text("page") {
        close(shell, "start-menu", cx);
        dispatch(shell, ShellEvent::StartMenuClose, cx);
        // #EDE-363: THE link router (a board: its shell window).
        link_open(shell, &key, cx);
    } else if let Some(identifier) = text("issue") {
        let source = issues::issue_source(&json!({"source": target["source"], "sourceId": target["sourceId"]}));
        close(shell, "start-menu", cx);
        dispatch(shell, ShellEvent::StartMenuClose, cx);
        issue_open(shell, source, &identifier, cx);
    } else if let Some(desktop) = text("local") {
        close(shell, "start-menu", cx);
        dispatch(shell, ShellEvent::StartMenuClose, cx);
        if shell.borrow().model.local.open.as_deref() != Some(desktop.as_str()) {
            local_open(shell, &desktop, cx);
        }
        // #AOS-53: no board: `local_open` told the holder already; its
        // windows come forward, nothing is launched.
        match text("board") {
            Some(board) => holder_page_open(shell, format!("board:{board}"), start_menu_token(shell), cx),
            None => {
                bring_forward(shell, &EXPONENTIAL_APPS);
            }
        }
    }
}

/// The holder on a Local desktop goes back to the login (the tree's pages
/// are the login's). #EXP-2782: the Exponential app leaves the desktop on
/// the login's own link (`exponential://login`: no team in it).
fn holder_back_from_local(shell: &SharedShell, cx: &mut App) {
    if !on_local(shell) || shell.borrow().workspaces.session_account().is_none() {
        return;
    }
    local_close(shell, cx);
    if !shell.borrow().workspaces.demo() {
        accounts::ide_send(&accounts::login_deep_link());
    }
}

/// An xdg-activation token for the window a menu press opens.
fn start_menu_token(shell: &SharedShell) -> Option<String> {
    with_ede(shell, |ede| ede.launch_token())
}

/// #EDE-65: the start menu's query: the apps at once, the issues once the
/// keys rest (the debounce) and ranked off the main loop.
const ISSUE_SEARCH_DEBOUNCE: Duration = Duration::from_millis(120);

fn start_menu_query(shell: &SharedShell, query: String, cx: &mut App) {
    let changed = shell.borrow().model.start_menu.query != query;
    dispatch(shell, ShellEvent::StartMenuQuery { query }, cx);
    // #EDE-92: new text = the results start at their top, on the first row
    // (Enter's flush of the same text keeps the place).
    if changed {
        for name in ["start-menu", "menu"] {
            shell.borrow().surfaces.reveal_top(name, "rows_scroll", cx);
        }
    }
    issues_search(shell, cx);
}

fn issues_search(shell: &SharedShell, cx: &mut App) {
    let generation = {
        let mut s = shell.borrow_mut();
        s.issue_search += 1;
        if s.model.start_menu.query.trim().is_empty() {
            s.issue_hits.clear();
            return;
        }
        s.issue_search
    };
    let shell = shell.clone();
    cx.spawn(async move |cx| {
        cx.background_executor().timer(ISSUE_SEARCH_DEBOUNCE).await;
        let Some((index, query)) = ({
            let s = shell.borrow();
            (s.issue_search == generation).then(|| (s.issue_index.clone(), s.model.start_menu.query.clone()))
        }) else {
            return;
        };
        // #EDE-258: the teams' issues are the holder's (its one store), the
        // Local desktops' the shell's own; team hits first, as the engine
        // ranks within each.
        let hits = cx
            .background_executor()
            .spawn(async move {
                let mut hits = holder_feeds::search(&query);
                hits.extend(issues::search(&index, &query));
                hits.truncate(uicore_model::START_MENU_ISSUE_LIMIT);
                hits
            })
            .await;
        if shell.borrow().issue_search != generation {
            return;
        }
        shell.borrow_mut().issue_hits = hits;
        cx.update(|cx| model_changed(&shell, cx));
    })
    .detach();
}

/// #EDE-65: the issue pool, read again each time the menu opens (the
/// stores' SQLite off the main loop); a query typed meanwhile ranks after.
fn issues_reindex(shell: &SharedShell, cx: &mut App) {
    let sources = shell.borrow().workspaces.issue_sources();
    let shell = shell.clone();
    cx.spawn(async move |cx| {
        let index = match sources {
            Some(sources) => cx.background_executor().spawn(async move { issues::build(sources) }).await,
            None => issues::demo_index(),
        };
        tracing::debug!(issues = index.len(), "start menu issue pool");
        shell.borrow_mut().issue_index = Arc::new(index);
        let desktops = shell.borrow().workspaces.local_desktops();
        if !shell.borrow().workspaces.demo() {
            let local = cx.background_executor().spawn(async move { issues::local_tree(desktops) }).await;
            shell.borrow_mut().local_tree = local;
        }
        cx.update(|cx| model_changed(&shell, cx));
        cx.update(|cx| issues_search(&shell, cx));
    })
    .detach();
}

/// Opens an on-demand layer document by name, if it is not open.
fn open_on_demand(shell: &SharedShell, name: &str, cx: &mut App) {
    if shell.borrow().surfaces.is_open(name) {
        return;
    }
    let doc = document(&shell.borrow(), name);
    match doc {
        Some(doc) if matches!(doc.surface, SurfaceHeader::Layer { .. } | SurfaceHeader::Window { .. }) => open_layer(shell, &doc, cx),
        _ => tracing::warn!(document = name, "no such layer document"),
    }
}

/// The popup documents a press outside them closes (`popups.dismiss`):
/// those open when it was pressed (`pressed_at`, the event's stamp). One the
/// press itself opened (the start menu from its button) stays: its press
/// reaches the shell before the event does, or after (#EDE-89).
/// The popup documents open now (the tray applets, the menus).
fn open_popups(s: &Shell) -> Vec<String> {
    let ui = s.ui.lock().unwrap_or_else(|p| p.into_inner());
    s.surfaces.open_names().filter(|n| ui.document(n).is_some_and(|d| matches!(d.surface, SurfaceHeader::Popup { .. }))).map(String::from).collect()
}

fn popups_to_dismiss(open: &[(String, Option<i64>)], pressed_at: i64) -> Vec<String> {
    open.iter().filter(|(_, opened)| opened.is_none_or(|at| at < pressed_at)).map(|(name, _)| name.clone()).collect()
}

/// A key the compositor kept for the shell (#EDE-12), at the compositor's
/// stamp `at` (epoch ms).
fn hotkey(shell: &SharedShell, name: &str, at: i64, cx: &mut App) {
    tracing::info!(name, "hotkey");
    match name {
        "switcher.next" => switcher_step(shell, ShellEvent::AltTabNext, cx),
        "switcher.prev" => switcher_step(shell, ShellEvent::AltTabPrev, cx),
        "switcher.next-app" => switcher_step(shell, ShellEvent::AltTabNextApp, cx),
        "switcher.prev-app" => switcher_step(shell, ShellEvent::AltTabPrevApp, cx),
        "switcher.commit" => switcher_commit(shell, None, cx),
        "switcher.cancel" => switcher_close(shell, cx),
        "menu.toggle" => start_menu_toggle(shell, cx),
        "agent.toggle" => assistant_open(shell, cx),
        // #EDE-369: Super+G opens the Agent spaces window (on the display the
        // pointer is on: the compositor places a new window there) or shuts it.
        "spaces.toggle" => {
            let open = shell.borrow().spaces.window_wanted();
            if open {
                agent_spaces_shut(shell, cx);
            } else {
                shell.borrow_mut().spaces.open(None);
                spaces_changed(shell, cx);
            }
        }
        // #EDE-315: Super+V, the clipboard manager.
        "clipboard.toggle" => toggle_popup(shell, clipboard::POPUP, cx),
        // #EDE-243: Cinnamon's notifications applet keys and the grouped window list's Super+1…9.
        "notifications.open" => toggle_popup(shell, "notification-center", cx),
        "notifications.clear" => notifications_clear(shell, cx),
        n if n.starts_with("taskbar.activate.") || n.starts_with("taskbar.launch.") => {
            if let Some(i) = n.rsplit('.').next().and_then(|d| d.parse::<usize>().ok()).filter(|i| (1..=9).contains(i)) {
                taskbar_hotkey(shell, i - 1, n.starts_with("taskbar.launch."), cx);
            }
        }
        "expo.toggle" => overlay_toggle(shell, "expo", cx),
        "scale.toggle" => overlay_toggle(shell, "scale", cx),
        // #EDE-263: Escape (the compositor keeps it while one is open) closes Expo and Scale, as on Cinnamon.
        // #EDE-353: and leaves the full-screen agent space view (the compositor
        // keeps it while that view is up, unless the person's keys go into the space).
        "overlay.close" => {
            let mut closed = false;
            for name in ["expo", "scale"] {
                if shell.borrow().surfaces.is_open(name) {
                    overlay_close(shell, name, cx);
                    closed = true;
                }
            }
            // #EDE-369: back to the Agent spaces window's grid.
            if !closed && shell.borrow().spaces.window.as_ref().is_some_and(|w| w.full.is_some()) {
                agent_spaces_grid(shell, cx);
            }
        }
        "volume.up" | "volume.down" => osd_show(shell, system::volume_step(name == "volume.up"), cx),
        "volume.mute" => osd_show(shell, system::volume_toggle_mute(), cx),
        "mic.mute" => osd_show(shell, system::mic_toggle_mute(), cx),
        "brightness.up" | "brightness.down" => osd_show(shell, system::brightness_step(name == "brightness.up"), cx),
        "media.play" | "media.next" | "media.prev" => system::media(name),
        "terminal" => match system::terminal_command() {
            Some(t) => person_launch(shell, t),
            None => tracing::warn!("no terminal emulator installed"),
        },
        name if screenshot::from_hotkey(name).is_some() => {
            let (what, clip) = screenshot::from_hotkey(name).unwrap_or((screenshot::What::Screen, false));
            screenshot_key(shell, what, clip, cx);
        }
        "popups.dismiss" => {
            let (names, menu_stays) = {
                let s = shell.borrow();
                let ui = s.ui.lock().unwrap_or_else(|p| p.into_inner());
                let open: Vec<(String, Option<i64>)> = s.surfaces.open_names().filter(|n| ui.document(n).is_some_and(|d| matches!(d.surface, SurfaceHeader::Popup { .. }))).map(|n| (n.to_string(), s.popups_opened.get(n).copied())).collect();
                let names = popups_to_dismiss(&open, at);
                let menu_stays = open.iter().any(|(n, _)| (n == "start-menu" || n == "menu") && !names.contains(n));
                (names, menu_stays)
            };
            for n in &names {
                close(shell, n, cx);
            }
            // #EDE-75: a closing Popover's change reads the shell: the borrow ends first.
            // #AOS-64: a menu the press itself opened stays.
            let hosted = shell.borrow().surfaces.hosted_layers_before(at);
            uicore_gpui::dismiss_hosted(hosted, cx);
            let (previews, menu_open) = {
                let s = shell.borrow();
                (s.model.taskbar.previews.is_some(), s.model.start_menu.open)
            };
            if !names.is_empty() || previews || menu_open {
                if !menu_stays {
                    dispatch(shell, ShellEvent::StartMenuClose, cx);
                }
                previews_set(shell, None, cx);
            }
        }
        other => tracing::info!(name = other, "hotkey without a handler"),
    }
}

/// Clear all: every notification closed and every inbox entry the bell
/// lists marked read (Shift+Super+C, #EDE-243, and the bell's button).
fn notifications_clear(shell: &SharedShell, cx: &mut App) {
    let ids: Vec<u32> = shell.borrow().notifications.list.iter().map(|n| n.id).collect();
    for id in ids {
        notification_close(shell, id, 2, cx);
    }
    // #EDE-65: and every inbox entry it lists is marked read.
    let keys: Vec<String> = shell.borrow().notifications.inbox.iter().map(|i| i.key.clone()).collect();
    for key in keys {
        inbox_mark_read(shell, &key, cx);
    }
    close(shell, "notification-center", cx);
}

/// #EDE-243, Cinnamon's grouped window list's Super+1…9: the nth button
/// (pinned apps first): no window launches it, else its last focused window
/// comes forward, and a press while it is focused cycles the group; with
/// Shift a new instance.
fn taskbar_hotkey(shell: &SharedShell, index: usize, launch: bool, cx: &mut App) {
    let (app, next) = {
        let s = shell.borrow();
        let Some(button) = uicore_model::taskbar_buttons(&s.model).into_iter().nth(index) else { return };
        let next = if launch || button.windows.is_empty() {
            None
        } else if button.focused {
            match uicore_model::taskbar_scroll(&s.model, &button.key, uicore_model::ScrollDirection::Down) {
                Some(TaskbarPress::Focus { id }) => Some(id),
                _ => None,
            }
        } else {
            s.model.mru.iter().find(|id| button.windows.contains(id)).cloned().or_else(|| button.windows.first().cloned())
        };
        (button.app, next)
    };
    match next.and_then(|id| ede_protocol::WindowId::new(&id).ok()) {
        Some(id) => {
            with_ede(shell, |ede| ede.focus(id));
        }
        None => launch_or_own(shell, &app, cx),
    }
}

/// Expo / Scale (#EDE-49): an on-demand overlay document with every
/// window's thumbnail, toggled by its hotkey.
fn overlay_toggle(shell: &SharedShell, name: &str, cx: &mut App) {
    if shell.borrow().surfaces.is_open(name) {
        overlay_close(shell, name, cx);
        return;
    }
    if document(&shell.borrow(), name).is_none() {
        tracing::info!(document = name, "no overlay document");
        return;
    }
    // One overview at a time.
    for other in ["expo", "scale"] {
        if other != name && shell.borrow().surfaces.is_open(other) {
            overlay_close(shell, other, cx);
        }
    }
    overlays_refresh(shell);
    open_on_demand(shell, name, cx);
    thumbnails_retarget(shell);
    refresh(shell, cx);
}

fn overlay_close(shell: &SharedShell, name: &str, cx: &mut App) {
    close(shell, name, cx);
    thumbnails_retarget(shell);
}

/// Cinnamon's `alttab-switcher-delay`: a quick Alt+Tab flips windows
/// without the popup ever showing.
const SWITCHER_DELAY: Duration = Duration::from_millis(100);

/// Alt+Tab / Alt+`: the first step opens Alt-Tab and arms the delay, the
/// next ones move the selection.
fn switcher_step(shell: &SharedShell, event: ShellEvent, cx: &mut App) {
    let fresh = !shell.borrow().model.alt_tab.open;
    dispatch(shell, event, cx);
    if !shell.borrow().model.alt_tab.open {
        return;
    }
    if !fresh {
        if shell.borrow().model.alt_tab.shown {
            switcher_refresh(shell);
            refresh(shell, cx);
        }
        return;
    }
    let generation = {
        let mut s = shell.borrow_mut();
        s.switcher_generation += 1;
        s.switcher_generation
    };
    let s = shell.clone();
    cx.spawn(async move |cx| {
        cx.background_executor().timer(SWITCHER_DELAY).await;
        cx.update(|cx| {
            let current = s.borrow().switcher_generation == generation && s.borrow().model.alt_tab.open;
            if current {
                switcher_show(&s, cx);
            }
        });
    })
    .detach();
}

/// The delay elapsed with Alt held: the popup, sized to its windows, centred.
fn switcher_show(shell: &SharedShell, cx: &mut App) {
    dispatch(shell, ShellEvent::AltTabShow, cx);
    if !shell.borrow().model.alt_tab.shown {
        return;
    }
    switcher_refresh(shell);
    open_on_demand(shell, "switcher", cx);
    thumbnails_retarget(shell);
    refresh(shell, cx);
}

/// `/switcher`: the Alt-Tab order with the selection, the app icons, the
/// thumbnails and the selected window's title (the line under the tiles).
fn switcher_refresh(shell: &SharedShell) {
    let value = {
        let s = shell.borrow();
        switcher_feed(&s.model, switcher_fits(focused_output_size(&s).0), |app| app_icon(&s, app), |app| window_concept(&s, app), |id| s.thumbnails.get(id).cloned().unwrap_or_default())
    };
    shell.borrow_mut().feed.set("/switcher", value);
}

/// At most `fits` tiles are fed: with more windows than the output has room
/// for, the page of them the selection is on.
fn switcher_feed(model: &ShellState, fits: usize, icon: impl Fn(&str) -> String, concept: impl Fn(&str) -> Option<String>, thumbnail: impl Fn(&str) -> String) -> Value {
    let order = uicore_model::alt_tab_order(model);
    let selected = model.alt_tab.selected;
    let mut title = String::new();
    let windows: Vec<Value> = order
        .iter()
        .enumerate()
        .skip(switcher_page(order.len(), selected, fits))
        .take(fits)
        .filter_map(|(i, id)| {
            let w = model.windows.iter().find(|w| &w.id == id)?;
            if i == selected {
                title = w.title.clone();
            }
            // The shell's own windows wear the panel's icon for them.
            let concept = concept(&w.app);
            Some(json!({"id": id, "title": w.title, "app": w.app, "icon": icon(&w.app), "builtin": concept.is_some(), "concept": concept.as_deref().unwrap_or("nav-apps"), "minimized": w.minimized, "selected": i == selected, "thumbnail": thumbnail(id)}))
        })
        .collect();
    json!({"windows": windows, "title": title})
}

/// The switcher's width for `n` tiles: Mint's popup hugs its entries,
/// as many as the output has room for ([`switcher_fits`]).
fn switcher_width(n: usize, output_width: u32) -> u32 {
    let n = n.clamp(1, switcher_fits(output_width)) as u32;
    SWITCHER_FRAME + n * SWITCHER_TILE + (n - 1) * SWITCHER_GAP
}

/// `tile` in switcher.express (a 148 px thumbnail, `$spacing.sm` around it).
const SWITCHER_TILE: u32 = 168;
const SWITCHER_GAP: u32 = 10;
/// `$spacing.lg` and the hairline, on both sides.
const SWITCHER_FRAME: u32 = 2 * (20 + 1);

/// How many tiles stand side by side on an output this wide.
fn switcher_fits(output_width: u32) -> usize {
    let room = output_width.saturating_sub(2 * shell_layout().panel_margin + SWITCHER_FRAME);
    (((room + SWITCHER_GAP) / (SWITCHER_TILE + SWITCHER_GAP)) as usize).max(1)
}

/// The first of the `fits` tiles shown of `n`: pages, so the tiles stand
/// still while the selection walks over them; the last page is a full one.
fn switcher_page(n: usize, selected: usize, fits: usize) -> usize {
    (selected / fits * fits).min(n.saturating_sub(fits))
}

/// The room an overview has on an output: the work area less 16 px a side.
fn overview_room((width, height): (u32, u32)) -> (u32, u32) {
    (width.saturating_sub(32), height.saturating_sub(shell_layout().taskbar_height + 32))
}

/// Expo above its tiles, a tile's gap, and what a tile wants to be tall
/// (`root`, `tiles` and `tile` in expo.express: two rows of previews).
const EXPO_HEAD: u32 = 82;
const EXPO_GAP: u32 = 16;
const EXPO_TILE: u32 = 365;

/// Expo's size for `n` workspaces, two to a row: all of them show, three
/// rows and more in smaller tiles.
fn expo_size(n: usize, output: (u32, u32)) -> (u32, u32) {
    let rows = n.max(1).div_ceil(2) as u32;
    let (width, height) = overview_room(output);
    (width.min(1200), (EXPO_HEAD + rows.min(2) * (EXPO_TILE + EXPO_GAP)).min(height))
}

/// How tall each of `n` workspaces' tiles is in an Expo `height` tall.
fn expo_tile(n: usize, height: u32) -> u32 {
    let rows = n.max(1).div_ceil(2) as u32;
    (height.saturating_sub(EXPO_HEAD) / rows).saturating_sub(EXPO_GAP).clamp(1, EXPO_TILE)
}

/// Scale's size for `n` windows (`scale_window` in scale.express, 296 px
/// wide and 206 tall), up to four to a row; more rows than fit scroll.
fn scale_size(n: usize, output: (u32, u32)) -> (u32, u32) {
    let (width, height) = overview_room(output);
    let fits = ((width.saturating_sub(42) + 16) / 312).clamp(1, 4) as usize;
    let columns = if n > fits && n <= 2 * fits { n.div_ceil(2) } else { n.clamp(1, fits) };
    let rows = n.max(1).div_ceil(columns) as u32;
    ((26 + 312 * columns as u32).max(480).min(width), (66 + 222 * rows).max(320).min(height))
}

/// The windows the capture loop photographs: the switcher's while it is
/// open, the previews' while they show, every window while Expo or Scale
/// is up; nothing otherwise.
fn thumbnail_windows(s: &Shell) -> Vec<String> {
    if s.surfaces.is_open("expo") || s.surfaces.is_open("scale") {
        s.model.windows.iter().map(|w| w.id.clone()).collect()
    } else if s.model.alt_tab.shown {
        uicore_model::alt_tab_order(&s.model)
    } else if let Some(key) = s.model.taskbar.previews.as_deref() {
        uicore_model::button_windows(&s.model, key).1.into_iter().map(|w| w.id.clone()).collect()
    } else {
        Vec::new()
    }
}

/// #EXP-2024: the first display as the live view's box reads it (`/outputs`).
fn first_display(s: &Shell) -> uicore_model::spaces::Display {
    let (width, height) = output_size(s);
    let scale = primary_output_json(s).and_then(|o| o["scale"].as_f64()).filter(|v| *v > 0.0).unwrap_or(1.0);
    uicore_model::spaces::Display { width, height, scale }
}

/// #EXP-2024: the taskbar's Agent spaces list is open (its hosted Popover).
fn spaces_list_open(s: &Shell) -> bool {
    s.surfaces.hosted_layers().iter().any(|(_, owner)| owner == spaces::LIST)
}

/// #EDE-369: the Agent spaces window as the compositor lists it (the
/// shell's own window of that app id, not minimised).
fn agent_spaces_listed(s: &Shell) -> Option<&ede_protocol::WindowInfo> {
    s.windows.iter().find(|w| w.app_id.as_deref() == Some(ede_protocol::SPACE_VIEW_APP_ID) && w.is_persons())
}

/// #EXP-2024: why a space's picture cannot be seen now: the lock; a
/// fullscreen window over the first display (the tray); #EDE-369: the
/// Agent spaces window minimised.
fn spaces_pause(s: &Shell) -> spaces::Pause {
    let window_hidden = agent_spaces_listed(s).is_some_and(|w| w.minimized);
    spaces::Pause { locked: s.locked, fullscreen: spaces::fullscreen_over(&s.windows, s.model.workspaces.active, s.first_output), window_hidden }
}

/// What THE capture loop photographs, derived from what is open now (the
/// switcher, the previews, Expo; the Agent spaces list and window, the
/// tray), nothing while locked; the loop wakes only when it moved.
fn thumbnails_retarget(shell: &SharedShell) {
    let s = shell.borrow();
    let plan = spaces::plan(thumbnail_windows(&s), &s.spaces, s.surfaces.is_open(spaces::VIEW), spaces_list_open(&s), s.surfaces.is_open(spaces::TRAY), spaces_pause(&s), first_display(&s));
    s.captures.set_plan(plan);
}

/// #EXP-2024: what the capture loop said of the spaces, into the shell.
fn capture_out(shell: &SharedShell, out: captures::Out, cx: &mut App) {
    match out {
        captures::Out::Window { id, url } => thumbnail_arrived(shell, id, url),
        captures::Out::Spaces(list) => {
            let new_session = {
                let mut s = shell.borrow_mut();
                let known: HashSet<String> = s.spaces.sessions.iter().map(|x| x.id.clone()).collect();
                let new = list.iter().any(|x| !known.contains(x.session_id.as_str()));
                s.spaces.listed(list);
                new
            };
            // A space of a session the titles have not read yet: read them.
            if new_session {
                exp_tray_refresh(shell, cx);
            }
            spaces_changed(shell, cx);
        }
        captures::Out::Picture { space, view, url } => {
            shell.borrow_mut().spaces.picture(&space, view, url);
            spaces_feed(shell);
        }
        captures::Out::Failing { space, view } => {
            shell.borrow_mut().spaces.picture(&space, view, String::new());
            spaces_feed(shell);
        }
        captures::Out::Parked(list) => {
            let new_session = {
                let mut s = shell.borrow_mut();
                let known: HashSet<String> = s.spaces.sessions.iter().map(|x| x.id.clone()).collect();
                let new = list.iter().any(|x| !known.contains(x));
                s.spaces.parked(list);
                new
            };
            if new_session {
                exp_tray_refresh(shell, cx);
            }
            spaces_feed(shell);
        }
        // #EDE-340: the computer-use tray's rows for the screen permissions;
        // its popup closes with the last thing it shows.
        captures::Out::Screens(list) => {
            let (was, shown) = {
                let mut s = shell.borrow_mut();
                let was = s.spaces.tray_shown();
                s.spaces.held(&list);
                (was, s.spaces.tray_shown())
            };
            spaces_feed(shell);
            if was && !shown && shell.borrow().surfaces.is_open(spaces::TRAY) {
                close(shell, spaces::TRAY, cx);
            }
            refresh(shell, cx);
        }
        captures::Out::Gone { space } => {
            shell.borrow_mut().spaces.gone(&space);
            shell.borrow().captures.ask(captures::Ask::List);
            spaces_changed(shell, cx);
        }
    }
}

/// `/spaces`, `/agentSpaces` and `/cuTray` from what the shell knows now.
fn spaces_feed(shell: &SharedShell) {
    let mut s = shell.borrow_mut();
    let (list, window, tray) = (s.spaces.feed(), agent_spaces_feed(&s), cu_tray_feed(&s));
    s.feed.set("/spaces", list);
    s.feed.set("/agentSpaces", window);
    s.feed.set("/cuTray", tray);
}

/// The holder's `sessions` feed (each chat's working sessions and their
/// steps); the demo's own in the goldens.
fn tray_sessions(s: &Shell) -> Vec<uicore_model::spaces::TraySession> {
    let sessions: Vec<uicore_model::spaces::TraySession> =
        s.holder_feeds.feeds["sessions"].as_array().into_iter().flatten().filter_map(|e| serde_json::from_value(e.clone()).ok()).collect();
    if s.spaces.demo && sessions.is_empty() {
        spaces::demo_tray_sessions()
    } else {
        sessions
    }
}

/// #EDE-266: the computer-use tray over the holder's `sessions` feed.
fn cu_tray_feed(s: &Shell) -> Value {
    s.spaces.tray_feed(&tray_sessions(s), s.surfaces.is_open(spaces::VIEW))
}

/// #EDE-369: the display the Agent spaces window is on (its scale), else the first.
fn agent_spaces_display(s: &Shell) -> uicore_model::spaces::Display {
    let first = first_display(s);
    let Some(w) = agent_spaces_listed(s) else { return first };
    let Some(output) = output_of(&s.person_outputs, w) else { return first };
    let scale = s.feed.get("/outputs").and_then(Value::as_array).into_iter().flatten().find(|o| o["x"].as_i64() == Some(output.0 as i64) && o["y"].as_i64() == Some(output.1 as i64)).and_then(|o| o["scale"].as_f64()).filter(|v| *v > 0.0);
    uicore_model::spaces::Display { width: output.2.max(0) as u32, height: output.3.max(0) as u32, scale: scale.unwrap_or(first.scale) }
}

/// #EDE-369: `/agentSpaces`.
fn agent_spaces_feed(s: &Shell) -> Value {
    s.spaces.window_feed(&tray_sessions(s), agent_spaces_display(s))
}

/// #EDE-266: a press in the computer-use tray or the Agent spaces window,
/// on the space it names (else the tray's selected one).
fn cu_press(shell: &SharedShell, press: spaces::TrayPress, space: Option<String>, cx: &mut App) {
    let target = {
        let s = shell.borrow();
        let id = space.clone().or_else(|| s.spaces.tray_space().map(|sp| sp.id.to_string()));
        id.and_then(|id| s.spaces.space(&id).map(|sp| (id, sp.session_id.to_string())))
    };
    match press {
        spaces::TrayPress::Select(id) => shell.borrow_mut().spaces.selected = Some(id),
        // #EDE-369: Open = the window with that space full screen; All spaces = its grid.
        spaces::TrayPress::Open | spaces::TrayPress::Full => {
            if let Some((id, _)) = target {
                agent_spaces_full(shell, Some(&id), cx);
            }
        }
        // The tray's footer and the start menu's Agent spaces: the popup makes way.
        spaces::TrayPress::All => {
            close(shell, spaces::TRAY, cx);
            close(shell, "start-menu", cx);
            agent_spaces_grid(shell, cx);
        }
        spaces::TrayPress::Grid => agent_spaces_grid(shell, cx),
        spaces::TrayPress::Tile => {
            let double = match (&space, &target) {
                (Some(space), Some(_)) => shell.borrow_mut().spaces.tile_press(space, std::time::Instant::now()),
                _ => false,
            };
            if double {
                agent_spaces_full(shell, space.as_deref(), cx);
            }
            return;
        }
        // #EDE-272: Stop parks the session's computer use first (its next
        // call is refused "stopped by user" instead of making a new space),
        // then ends the space.
        spaces::TrayPress::Stop => {
            if let Some((id, session)) = target {
                let s = shell.borrow();
                s.captures.ask(captures::Ask::Park { session, parked: true });
                s.captures.ask(captures::Ask::Close(id));
            }
        }
        // #EDE-310: a list row's Close ends that space alone (the old list's
        // DestroySpace): its session's computer use is not parked.
        spaces::TrayPress::Close(_) => {
            if let Some((id, _)) = target {
                shell.borrow().captures.ask(captures::Ask::Close(id));
            }
        }
        spaces::TrayPress::Allow(session) => {
            shell.borrow().captures.ask(captures::Ask::Park { session, parked: false });
        }
        // #EDE-340: the row goes when the compositor says the permission ended.
        spaces::TrayPress::TakeBack(session) => {
            shell.borrow().captures.ask(captures::Ask::TakeBack { session });
            return;
        }
        spaces::TrayPress::Control(control) => {
            let Some((id, _)) = target else { return };
            // #EDE-369: Take over drives through the space's picture: its
            // tile where the grid shows one, else the window with that
            // space full screen.
            if control == uicore_model::spaces::SpaceControl::Person {
                let shown = {
                    let s = shell.borrow();
                    s.spaces.shown(s.surfaces.is_open(spaces::VIEW), &id, agent_spaces_display(&s)).is_some()
                };
                if !shown {
                    agent_spaces_full(shell, Some(&id), cx);
                }
            }
            shell.borrow_mut().spaces.asked.insert(id, control);
        }
    }
    spaces_changed(shell, cx);
}

/// #EDE-369: the window open with `space` full screen on the display it is on.
fn agent_spaces_full(shell: &SharedShell, space: Option<&str>, cx: &mut App) {
    shell.borrow_mut().spaces.open(space);
    close(shell, spaces::TRAY, cx);
    if shell.borrow().surfaces.is_open(spaces::VIEW) {
        let on = shell.borrow().spaces.fullscreen();
        shell.borrow().surfaces.set_fullscreen(spaces::VIEW, on, cx);
    }
    spaces_changed(shell, cx);
}

/// #EDE-369: the window open on its grid (out of a full screen).
fn agent_spaces_grid(shell: &SharedShell, cx: &mut App) {
    let was_full = shell.borrow().spaces.window.as_ref().is_some_and(|w| w.full.is_some());
    shell.borrow_mut().spaces.open(None);
    if was_full {
        shell.borrow().surfaces.set_fullscreen(spaces::VIEW, false, cx);
    }
    spaces_changed(shell, cx);
}

/// #EDE-369: the window shut (Super+G, its frame's close).
fn agent_spaces_shut(shell: &SharedShell, cx: &mut App) {
    shell.borrow_mut().spaces.shut();
    spaces_changed(shell, cx);
}

/// #EDE-266: what the compositor is told of who drives each space: a space
/// the person drives gets its picture's rect in the Agent spaces window
/// (its tile, or its full screen; again when it moves); one whose picture
/// is not on screen (the window shut, another space full screen, a grid
/// that scrolls) is paused, never handed back unasked; the rest as asked.
fn cu_control_sync(shell: &SharedShell) {
    let asks = {
        let mut s = shell.borrow_mut();
        let display = agent_spaces_display(&s);
        let window_open = s.surfaces.is_open(spaces::VIEW) && !spaces_pause(&s).window_hidden;
        let mut asks = Vec::new();
        for (space, control) in s.spaces.controls() {
            let (control, view) = match control {
                uicore_model::spaces::SpaceControl::Person => match s.spaces.shown(window_open, &space, display) {
                    Some(spaces::Shown::Grid(rect) | spaces::Shown::Full(rect)) => {
                        let rect = ede_protocol::SpaceViewRect { namespace: ede_protocol::SPACE_VIEW_NAMESPACE.into(), x: rect.x, y: rect.y, width: rect.width as i32, height: rect.height as i32 };
                        (control, Some(rect))
                    }
                    // Its picture went (the window shut, another space full screen): the agent waits.
                    None => (uicore_model::spaces::SpaceControl::Paused, None),
                },
                other => (other, None),
            };
            let wanted = (control, view.clone());
            // What the compositor already says needs no ask.
            let listed = s.spaces.space(&space).map(|sp| spaces::control_of(sp.control));
            if !s.spaces.sent.contains_key(&space) && view.is_none() && listed == Some(control) {
                s.spaces.sent.insert(space, wanted);
                continue;
            }
            if s.spaces.sent.get(&space) != Some(&wanted) {
                s.spaces.sent.insert(space.clone(), wanted);
                if control != uicore_model::spaces::SpaceControl::Person || view.is_some() {
                    s.spaces.asked.insert(space.clone(), control);
                }
                asks.push(captures::Ask::Control { space, control: spaces::wire_control(control), view });
            }
        }
        asks
    };
    for ask in asks {
        shell.borrow().captures.ask(ask);
    }
}

/// The spaces, the titles or the window moved: the feeds, the window
/// (opened, its title, shut), the tray closed with the last space, the
/// capture targets.
fn spaces_changed(shell: &SharedShell, cx: &mut App) {
    spaces_feed(shell);
    let (wanted, open, none) = {
        let s = shell.borrow();
        (s.spaces.window_wanted(), s.surfaces.is_open(spaces::VIEW), s.spaces.list.is_empty())
    };
    match (wanted, open) {
        (true, false) => {
            open_on_demand(shell, spaces::VIEW, cx);
            shell.borrow_mut().spaces.shown = true;
            if shell.borrow().spaces.fullscreen() {
                shell.borrow().surfaces.set_fullscreen(spaces::VIEW, true, cx);
            }
        }
        (false, true) => {
            shell.borrow_mut().spaces.shown = false;
            close(shell, spaces::VIEW, cx);
        }
        _ => {}
    }
    if wanted {
        let title = shell.borrow().feed.get("/agentSpaces").and_then(|v| v["title"].as_str().map(String::from)).unwrap_or_default();
        shell.borrow().surfaces.set_title(spaces::VIEW, &title, cx);
    }
    cu_control_sync(shell);
    spaces_feed(shell);
    // The last space ended: the tray popup closes with its button.
    // #EDE-340: not while a screen permission's row is in it.
    if none && shell.borrow().surfaces.is_open(spaces::TRAY) && shell.borrow().spaces.stopped.is_empty() && shell.borrow().spaces.screens.is_empty() {
        close(shell, spaces::TRAY, cx);
    }
    if none {
        let hosted: Vec<_> = shell.borrow().surfaces.hosted_layers().into_iter().filter(|(_, owner)| owner == spaces::LIST).collect();
        uicore_gpui::dismiss_hosted(hosted, cx);
    }
    thumbnails_retarget(shell);
    refresh(shell, cx);
}

/// #EDE-369: the window as the compositor lists it: its size (the grid,
/// the rects and the captures follow the person's moves and resizes), its
/// full screen (left by a key or the frame: the grid), minimised (no
/// captures); closed from its frame = shut.
fn agent_spaces_window(shell: &SharedShell, cx: &mut App) {
    let (closed, moved) = {
        let mut s = shell.borrow_mut();
        let display = agent_spaces_display(&s);
        let listed = agent_spaces_listed(&s).map(|w| ((w.width.max(0) as u32, w.height.max(0) as u32), w.fullscreen, display.scale));
        let hidden = agent_spaces_listed(&s).is_some_and(|w| w.minimized);
        let closed = s.spaces.shown && !s.surfaces.is_open(spaces::VIEW);
        let moved = s.spaces.window_seen(listed) || hidden != s.spaces.hidden;
        s.spaces.hidden = hidden;
        (closed, moved)
    };
    if closed {
        shell.borrow_mut().surfaces.reap_closed();
        let mut s = shell.borrow_mut();
        s.spaces.shut();
        s.spaces.shown = false;
    }
    if closed || moved {
        spaces_changed(shell, cx);
    }
}

/// A thumbnail arrived: the documents that show it.
fn thumbnail_arrived(shell: &SharedShell, id: String, url: String) {
    shell.borrow_mut().thumbnails.insert(id, url);
    switcher_refresh(shell);
    previews_refresh(shell);
    overlays_refresh(shell);
    let thumbs: Value = {
        let s = shell.borrow();
        json!(s.thumbnails)
    };
    shell.borrow_mut().feed.set("/thumbnails", thumbs);
}

/// Alt released (or a tile clicked): the selected window gets focus.
fn switcher_commit(shell: &SharedShell, pick: Option<ede_protocol::WindowId>, cx: &mut App) {
    let target = pick.or_else(|| {
        let s = shell.borrow();
        if !s.model.alt_tab.open {
            return None;
        }
        uicore_model::alt_tab_order(&s.model).get(s.model.alt_tab.selected).and_then(|id| ede_protocol::WindowId::new(id).ok())
    });
    if let Some(id) = target {
        with_ede(shell, |ede| ede.focus(id));
    }
    dispatch(shell, ShellEvent::AltTabCommit, cx);
    switcher_close(shell, cx);
}

/// The hovered tile's `altTab.select`: its index in the Alt-Tab order
/// (closed, or a window not listed: none).
fn alt_tab_hover(model: &ShellState, window: &str) -> Option<ShellEvent> {
    if !model.alt_tab.open {
        return None;
    }
    let index = uicore_model::alt_tab_order(model).iter().position(|id| id == window)?;
    (index != model.alt_tab.selected).then_some(ShellEvent::AltTabSelect { index: index as i64 })
}

/// #EDE-65: a hovered tile becomes the selection; the tiles and the title follow.
fn switcher_hover(shell: &SharedShell, window: &str, cx: &mut App) {
    let Some(event) = alt_tab_hover(&shell.borrow().model, window) else { return };
    dispatch(shell, event, cx);
    switcher_refresh(shell);
    refresh(shell, cx);
}

fn switcher_close(shell: &SharedShell, cx: &mut App) {
    dispatch(shell, ShellEvent::AltTabCancel, cx);
    shell.borrow_mut().feed.set("/switcher", json!({"windows": [], "title": ""}));
    close(shell, "switcher", cx);
    thumbnails_retarget(shell);
}

/// The OSD with a level, for 1.5 s.
fn osd_show(shell: &SharedShell, level: Option<system::Level>, cx: &mut App) {
    let Some(level) = level else { return };
    {
        let mut s = shell.borrow_mut();
        s.feed.set("/osd", json!({"icon": level.icon, "level": level.percent.min(100), "label": level.label()}));
        s.osd_until = Some(Instant::now() + Duration::from_millis(1500));
    }
    open_on_demand(shell, "osd", cx);
    refresh(shell, cx);
}

/// A screenshot key (Cinnamon's six): off the main loop, since the
/// area waits for the person's pick and a 7K picture takes a moment to
/// encode. A Cinnamon custom keybinding on the key runs instead (a launch
/// of the person's, so Flameshot's overlay takes the keyboard).
fn screenshot_key(shell: &SharedShell, what: screenshot::What, clip: bool, cx: &mut App) {
    let shell = shell.clone();
    cx.spawn(async move |cx| {
        let action = cx.background_executor().spawn(async move { screenshot::cinnamon_action(what, clip) }).await;
        match action {
            screenshot::Action::Nothing => return,
            screenshot::Action::Command(command) => {
                cx.update(|_| person_launch(&shell, &command));
                return;
            }
            screenshot::Action::Take => {}
        }
        let taken = cx
            .background_executor()
            .spawn(async move {
                let mut ede = control::connect().map_err(|e| e.to_string())?;
                screenshot::run(&mut ede, what, clip)
            })
            .await;
        match taken {
            Ok(Some(path)) => {
                // gnome-screenshot's shutter, and a short toast as the
                // flash: the file (its picture as the icon) or the clipboard.
                screenshot::shutter();
                let toast = match &path {
                    Some(path) => {
                        tracing::info!(path = %path.display(), "screenshot saved");
                        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                        let mut toast = own_toast("Screenshot saved".into(), name, now_ms());
                        toast.icon = format!("file://{}", path.display());
                        toast
                    }
                    None => {
                        tracing::info!("screenshot copied");
                        own_toast("Screenshot copied".into(), String::new(), now_ms())
                    }
                };
                cx.update(|cx| notification_push(&shell, toast, cx));
            }
            Ok(None) => {}
            Err(e) => {
                tracing::warn!("screenshot: {e}");
                cx.update(|cx| failed_action(&shell, "take", "the screenshot", &e, cx));
            }
        }
    })
    .detach();
}

/// Something on the session bus (#EDE-12).
fn dbus_event(shell: &SharedShell, event: dbus::Event, cx: &mut App) {
    match event {
        dbus::Event::Notified(n) => {
            tracing::info!(id = n.id, app = %n.app, summary = %n.summary, "notification");
            notification_push(shell, n, cx);
        }
        dbus::Event::CloseRequested(id) => notification_close(shell, id, 3, cx),
        dbus::Event::TrayChanged => tray_refresh(shell),
        dbus::Event::TrayItems(items) => {
            {
                let mut s = shell.borrow_mut();
                s.feed.set("/tray", Value::Array(items.iter().map(dbus::TrayItem::to_json).collect()));
                s.tray = items;
            }
            refresh(shell, cx);
        }
    }
}

/// A new row and its toast; a row the 100-row cut removes closes (#EDE-135).
fn notification_push(shell: &SharedShell, n: dbus::Notification, cx: &mut App) {
    let cut = shell.borrow_mut().notifications.push(n);
    if let Some(d) = shell.borrow().dbus.as_ref() {
        for id in cut {
            d.notification_closed(id, 1);
        }
    }
    notifications_changed(shell, cx);
}

/// A notification leaves (reason: 1 expired, 2 dismissed, 3 the app closed it).
fn notification_close(shell: &SharedShell, id: u32, reason: u32, cx: &mut App) {
    let was_there = shell.borrow_mut().notifications.remove(id);
    if was_there {
        if let Some(d) = shell.borrow().dbus.as_ref() {
            d.notification_closed(id, reason);
        }
    }
    notifications_changed(shell, cx);
}

/// #EDE-196: a press on desktop notification `id`: the action `key`, or
/// (`None`) the notification itself; see [`Notifications::invoke`].
fn notification_invoke(shell: &SharedShell, id: u32, key: Option<&str>, cx: &mut App) {
    let changed = {
        let mut s = shell.borrow_mut();
        let s = &mut *s;
        s.notifications.invoke(s.dbus.as_ref(), id, key)
    };
    if changed {
        notifications_changed(shell, cx);
    }
}

/// The toast surface shows while toasts exist; every document sees the data.
fn notifications_changed(shell: &SharedShell, cx: &mut App) {
    let any_toast = {
        let mut s = shell.borrow_mut();
        let json = s.notifications.to_json();
        s.feed.set("/notifications", json);
        s.notifications.any_toast()
    };
    if any_toast {
        open_on_demand(shell, "notifications", cx);
    } else {
        close(shell, "notifications", cx);
    }
    refresh(shell, cx);
}

/// #EDE-65: the accounts' inbox and Needs you again (a delta on a shape the
/// tray reads, a minute passed: the ages move). #EDE-141: the stores'
/// SQLite off the main loop (every row of eight shapes per account, once a
/// second while a sync streams), like the start menu's issue pool; one read
/// at a time, a refresh asked for meanwhile runs once it is in.
fn exp_tray_refresh(shell: &SharedShell, cx: &mut App) {
    if shell.borrow().demo {
        tray_apply(shell, inbox::demo_inbox(now_ms()), inbox::demo_needs_you(), cx);
        return;
    }
    off_loop::read(
        shell,
        |s| &mut s.tray_gate,
        |shell| {
            let s = shell.borrow();
            let (sources, read, wanted) = (s.workspaces.tray_sources(), s.notifications.read_locally.clone(), s.spaces.wanted_sessions().into_iter().collect::<HashSet<String>>());
            move || tray_read(&sources, &read, &wanted, now_ms())
        },
        |shell, (items, needs, space_sessions), cx| {
            // #EXP-2024: the spaces' titles ride on the same read.
            if shell.borrow().spaces.sessions != space_sessions {
                shell.borrow_mut().spaces.sessions = space_sessions;
                spaces_changed(shell, cx);
            }
            tray_apply(shell, items, needs, cx);
        },
        exp_tray_refresh,
        cx,
    );
}

/// The tray's rows off the accounts' stores: BLOCKING (SQLite), off the
/// main loop; #EXP-2024: and the titles of the agent spaces' sessions
/// (`wanted`), sealed ones opened with the keyrings of the account's
/// installs on this machine (#EDE-194: the app's and the CLI daemon's).
fn tray_read(sources: &[(String, String, Arc<sync::store::ShapeStore>)], read_locally: &HashSet<String>, wanted: &HashSet<String>, now_ms: i64) -> (Vec<inbox::InboxItem>, Vec<inbox::NeedsYouItem>, Vec<uicore_model::spaces::SpaceSession>) {
    let rows: Vec<inbox::AccountRows> = sources.iter().map(|(account, user, store)| inbox::AccountRows::read(account, user, store)).collect();
    let space_sessions = if wanted.is_empty() {
        Vec::new()
    } else {
        rows.iter().flat_map(|r| inbox::space_sessions(r, wanted, &sealed::space_opener(&r.account_id))).collect()
    };
    (rows.iter().flat_map(|r| inbox::inbox_items(r, read_locally)).collect(), rows.iter().flat_map(|r| inbox::needs_you_items(r, now_ms)).collect(), space_sessions)
}

/// The inbox and Needs you as read, into the bell and the tray.
fn tray_apply(shell: &SharedShell, items: Vec<inbox::InboxItem>, needs: Vec<inbox::NeedsYouItem>, cx: &mut App) {
    {
        let mut s = shell.borrow_mut();
        let since = s.started_ms;
        s.notifications.set_inbox(items, since);
        s.needs_you = needs;
        let needs = needs_feed(&s);
        s.feed.set("/needsYou", needs);
    }
    notifications_changed(shell, cx);
}

/// An inbox entry's press: marked read, the bell closes. #EDE-362: a
/// session's entry of the login's account opens the shell's chat window on
/// its chat; any other link goes the shell's one way for links (an issue
/// opens where the router sends it).
fn inbox_open(shell: &SharedShell, key: &str, cx: &mut App) {
    let item = shell.borrow().notifications.inbox_item(key);
    inbox_mark_read(shell, key, cx);
    close(shell, "notification-center", cx);
    let Some(item) = item else { return };
    if let Some(root) = item.chat.as_deref().filter(|_| holder_account_is(shell, &item.account_id)) {
        chat_show(shell, &assistant_chat::chat_page(root), cx);
        return;
    }
    if let Some(link) = item.link.as_deref() {
        link_open(shell, link, cx);
    }
}

/// #EDE-362: is `account_id` the login's own account (the holder's store,
/// the one the shell's chat window and holder pages read), on the login?
fn holder_account_is(shell: &SharedShell, account_id: &str) -> bool {
    !on_local(shell) && shell.borrow().workspaces.session_account().is_some_and(|a| a.id == account_id)
}

/// #EDE-362: the session area's presses: All chats and Needs you are the
/// shell's own windows, a row's Open its chat window; Stop and the answers
/// go to the holder over the bus. A Local desktop's (its own store) still
/// ask the app's pages.
fn sessions_press(shell: &SharedShell, press: sessions_area::Press, cx: &mut App) {
    use sessions_area::Press;
    let opens = matches!(press, Press::Menu(_) | Press::Open(_));
    if opens {
        close(shell, "sessions-panel", cx);
    }
    if opens && !on_local(shell) {
        match &press {
            Press::Menu(menu) if pages::base_document(menu).is_some() => page_show(shell, menu, cx),
            Press::Open(key) => match link_router::route_page(key) {
                link_router::Route::Chat(page) => chat_show(shell, &page, cx),
                _ => tracing::warn!(key, "session area: not a chat"),
            },
            _ => {}
        }
        return;
    }
    let token = opens.then(|| start_menu_token(shell)).flatten();
    sessions_area::send(press, token);
}

/// The inbox has no archive: the entry is marked read (the IDE's row press).
fn inbox_mark_read(shell: &SharedShell, key: &str, cx: &mut App) {
    let item = shell.borrow_mut().notifications.inbox_read(key);
    if let Some(item) = item {
        shell.borrow().workspaces.mark_read(&item.account_id, item.unread_ids);
    }
    notifications_changed(shell, cx);
}

/// #VAPP-357: an app's own notification's button: its server runs the app's
/// action and marks the row read. The entry leaves at once; when the action
/// failed it is back in the bell, and toasts again.
fn inbox_run_action(shell: &SharedShell, key: &str, action: u32, cx: &mut App) {
    let Some(item) = shell.borrow().notifications.inbox_item(key) else { return };
    let Some(id) = item.unread_ids.first().cloned() else { return };
    let run = shell.borrow().workspaces.run_action(&item.account_id, id, action);
    let Some(run) = run else { return };
    shell.borrow_mut().notifications.inbox_read(key);
    notifications_changed(shell, cx);
    let shell = shell.clone();
    cx.spawn(async move |cx| {
        let Err(err) = cx.background_executor().spawn(async move { run() }).await else { return };
        tracing::warn!("notifications.runAction: {err}");
        cx.update(|cx| {
            shell.borrow_mut().notifications.inbox_unread(item);
            notifications_changed(&shell, cx);
        });
    })
    .detach();
}

fn inbox_toast_hide(shell: &SharedShell, key: &str, cx: &mut App) {
    shell.borrow_mut().notifications.inbox_toasts.retain(|(k, _)| k != key);
    notifications_changed(shell, cx);
}

/// A Needs you row (a person's own document's `ede_needs_you_open`).
/// #EDE-362: the login's row opens the shell's chat window on the chat that
/// asked; another account's goes the shell's one way for links.
fn needs_you_open(shell: &SharedShell, key: &str, cx: &mut App) {
    let item = shell.borrow().needs_you.iter().find(|i| i.key() == key).cloned();
    close(shell, "needs-you", cx);
    let Some(item) = item else { return };
    if holder_account_is(shell, &item.account_id) {
        chat_show(shell, &assistant_chat::chat_page(&item.row.root_id), cx);
        return;
    }
    link_open(shell, &item.link(), cx);
}

/// The outputs as the Displays page binds them (#EDE-14).
/// #EDE-250: what `name` runs at now, as the Display page shows it.
fn current_output_setting(s: &Shell, name: &str) -> display_confirm::OutputSetting {
    if screens_of(s, "/outputsOff").iter().any(|o| o["name"].as_str() == Some(name)) {
        return display_confirm::OutputSetting { enabled: Some(false), ..Default::default() };
    }
    let outputs = screens_of(s, "/outputs");
    let o = outputs.iter().find(|o| o["name"].as_str() == Some(name));
    display_confirm::OutputSetting {
        mode: o.and_then(|o| o["current"].as_str()).filter(|m| !m.is_empty()).map(String::from),
        scale: o.and_then(|o| o["scale"].as_f64()),
        position: o.and_then(|o| Some((o["x"].as_i64()? as i32, o["y"].as_i64()? as i32))),
        transform: o.and_then(|o| o["transform"].as_str()).map(String::from),
        enabled: o.map(|_| true),
        primary: None,
    }
}

fn screens_of(s: &Shell, feed: &str) -> Vec<Value> {
    s.feed.get(feed).and_then(Value::as_array).cloned().unwrap_or_default()
}

/// #AOS-22: `name` switched on or off, as one change with one question. The
/// other screens are held where they stand, so they stay there, and Revert
/// and a later switch on find the whole arrangement again.
fn display_switch(s: &Shell, name: &str, on: bool) -> Vec<(String, display_confirm::OutputSetting, display_confirm::OutputSetting)> {
    let place = |o: &Value| Some((o["x"].as_i64()? as i32, o["y"].as_i64()? as i32));
    let mut screens = screens_of(s, "/outputs");
    screens.extend(screens_of(s, "/outputsOff").into_iter().filter(|o| o["name"].as_str() == Some(name)));
    screens
        .iter()
        .filter_map(|o| {
            let this = o["name"].as_str()?;
            let wanted = display_confirm::OutputSetting { position: place(o), enabled: (this == name).then_some(on), ..Default::default() };
            let primary = (this == name && o["primary"] == true).then_some(true);
            Some((this.to_string(), display_confirm::OutputSetting { primary, ..current_output_setting(s, this) }, wanted))
        })
        .collect()
}

/// Apply each output's setting (a change, or a revert) over ede-protocol;
/// `Err` = why the first one that was refused was.
fn apply_display(shell: &SharedShell, settings: &[(String, display_confirm::OutputSetting)]) -> Result<(), String> {
    let mut done = Ok(());
    // #AOS-22: what goes on first: the last screen never goes off.
    let (off, on): (Vec<_>, Vec<_>) = settings.iter().partition(|(_, s)| s.enabled == Some(false));
    for (name, setting) in on.into_iter().chain(off) {
        let set = ede_protocol::OutputSet { mode: setting.mode.clone(), scale: setting.scale, position: setting.position, transform: setting.transform.clone(), primary: setting.primary, enabled: setting.enabled };
        let mut s = shell.borrow_mut();
        let Some(ede) = s.ede.as_mut() else { return Err("no connection to the compositor".into()) };
        if let Err(e) = ede.set_output_with(name, &set) {
            tracing::warn!("{name}: {e}");
            done = done.and(Err(e.to_string()));
        }
    }
    done
}

/// A Display change the page asked for: write an unrelated pending one,
/// apply the new one, start its countdown.
fn display_step(shell: &SharedShell, step: display_confirm::Step, cx: &mut App) {
    let display_confirm::Step::Apply { apply, persist } = step;
    for (other, setting) in &persist {
        persist_display(shell, other, setting, cx);
    }
    // Refused: nothing to keep, back to what it was.
    if let Err(e) = apply_display(shell, &apply) {
        let back = shell.borrow_mut().display_confirm.revert();
        let _ = apply_display(shell, &back);
        let shell = shell.clone();
        cx.defer(move |cx| {
            {
                let mut s = shell.borrow_mut();
                let confirm = s.display_confirm.json();
                s.feed.set("/display/confirm", confirm);
                s.display_refused += 1;
            }
            outputs_refresh_relayout(&shell, cx);
            failed_action(&shell, "change", "the display", &e, cx);
            refresh(&shell, cx);
        });
        return;
    }
    let generation = shell.borrow().display_confirm.generation();
    display_countdown(shell, generation, cx);
}

/// `/display/layout` from `/outputs` (#EDE-313): the arrangement follows the
/// compositor unless the person is arranging.
fn sync_display_layout(s: &mut Shell) {
    let outputs = s.feed.get("/outputs").and_then(Value::as_array).cloned().unwrap_or_default();
    let screens = outputs
        .iter()
        .filter_map(|o| {
            Some(display_layout::Screen {
                name: o["name"].as_str()?.to_string(),
                label: o["label"].as_str().unwrap_or_default().to_string(),
                x: o["x"].as_i64().unwrap_or(0) as i32,
                y: o["y"].as_i64().unwrap_or(0) as i32,
                width: o["width"].as_i64()? as i32,
                height: o["height"].as_i64()? as i32,
                primary: o["primary"].as_bool().unwrap_or(false),
            })
        })
        .collect();
    let off = screens_of(s, "/outputsOff").iter().filter_map(|o| o["name"].as_str().map(String::from)).collect();
    s.display_layout.set_outputs(screens, off);
    let v = s.display_layout.json();
    s.feed.set("/display/layout", v);
}

/// A kept Display change into `compositor.toml`.
fn persist_display(shell: &SharedShell, name: &str, setting: &display_confirm::OutputSetting, cx: &mut App) {
    let written = settings::persist_output(name, setting.mode.as_deref(), setting.scale, setting.position, setting.transform.as_deref(), setting.enabled);
    if let Err(e) = written.and_then(|()| if setting.primary == Some(true) { settings::persist_primary(name) } else { Ok(()) }) {
        let shell = shell.clone();
        cx.defer(move |cx| failed_action(&shell, "save", "the display setting", &e, cx));
    }
}

/// One second at a time until Keep, Revert, a newer change, or the end:
/// then the output goes back. `/display/confirm` shows the seconds.
fn display_countdown(shell: &SharedShell, generation: u64, cx: &mut App) {
    let shell = shell.clone();
    {
        let mut s = shell.borrow_mut();
        let confirm = s.display_confirm.json();
        s.feed.set("/display/confirm", confirm);
    }
    cx.spawn(async move |cx| loop {
        cx.background_executor().timer(Duration::from_secs(1)).await;
        let ran_out = {
            let mut s = shell.borrow_mut();
            if s.display_confirm.generation() != generation {
                return;
            }
            let ran_out = s.display_confirm.tick(generation);
            let confirm = s.display_confirm.json();
            s.feed.set("/display/confirm", confirm);
            ran_out
        };
        let done = ran_out.is_some();
        if let Some(back) = ran_out {
            tracing::info!("display change not kept: back to {back:?}");
            let _ = apply_display(&shell, &back);
            let _ = cx.update(|cx| outputs_refresh_relayout(&shell, cx));
        }
        let _ = cx.update(|cx| refresh(&shell, cx));
        if done {
            return;
        }
    })
    .detach();
}

/// [`outputs_refresh`], and the open layer surfaces take the output's new
/// logical size when it changed. #EDE-250: a scale picked on the Display
/// page refreshed `/outputs` itself before the compositor's event came, so
/// the event saw no change and the taskbar and Settings kept the old size
/// (overflowing the output at a larger scale, short of it at a smaller one).
fn outputs_refresh_relayout(shell: &SharedShell, cx: &mut App) {
    let before = output_size(&shell.borrow());
    outputs_refresh(shell);
    if output_size(&shell.borrow()) != before {
        relayout(shell, cx);
    }
    grounds::cover(shell, cx);
}

fn outputs_refresh(shell: &SharedShell) {
    let outputs = with_ede(shell, |ede| ede.outputs()).unwrap_or_default();
    let off = with_ede(shell, |ede| ede.off_outputs()).unwrap_or_default();
    color_screens(shell, &outputs);
    let mut s = shell.borrow_mut();
    s.first_output = primary_of(&outputs).map(|o| (o.x, o.y, o.width, o.height));
    s.person_outputs = person_outputs(&outputs);
    let mut on = settings::outputs_json(&outputs);
    for o in &mut on {
        o["refused"] = json!(s.display_refused);
    }
    s.feed.set("/outputs", Value::Array(on));
    let mut off = settings::off_outputs_json(&off);
    for o in &mut off {
        o["refused"] = json!(s.display_refused);
    }
    s.feed.set("/outputsOff", Value::Array(off));
    sync_display_layout(&mut s);
    // #EDE-247: the tray's icons are drawn at the taskbar's output scale
    // (the taskbar stands on the person's primary output, #EDE-318).
    if let (Some(d), Some(o)) = (s.dbus.as_ref(), primary_of(&outputs)) {
        d.tray_scale(o.scale);
    }
}

/// Reads the tray items again, on the tray thread: [`dbus::Event::TrayItems`]
/// (#EDE-135: a hung tray app never holds up the shell).
fn tray_refresh(shell: &SharedShell) {
    if let Some(d) = shell.borrow().dbus.as_ref() {
        d.tray_refresh();
    }
}

/// A tray item pressed: `Activate` (#EDE-252, Cinnamon's xapp status
/// applet: an `ItemIsMenu` item's press opens its menu, the taskbar's Menu;
/// a right click opens any item's).
fn tray_press(shell: &SharedShell, service: &str) {
    if let Some(d) = shell.borrow().dbus.as_ref() {
        d.tray_activate(service);
    }
}

/// #EDE-252: a row of the start button's or the clock's context menu.
fn panel_menu(shell: &SharedShell, value: &str, cx: &mut App) {
    match value {
        "settings" => settings_show(shell, cx),
        "datetime" => settings_open_page(shell, "date-and-time", cx),
        // #EDE-314: the panel's right click.
        "add-widget" => designer::add_widget(shell, cx),
        "panel-settings" => settings_open_page(shell, "panel", cx),
        "history" => {
            history_refresh(shell);
            open_on_demand(shell, "history", cx);
            refresh(shell, cx);
        }
        "lock" => {
            with_ede(shell, |ede| ede.lock());
        }
        "logout" => logout_ask(shell, cx),
        // #AOS-34: the sound applet's checkboxes toggle.
        "mute" | "mute-mic" => {
            let on = {
                let s = shell.borrow();
                let feed = s.feed.get("/services/sound").cloned().unwrap_or_default();
                feed[if value == "mute" { "muted" } else { "micMuted" }].as_bool() != Some(true)
            };
            service_call(shell, "sound".into(), value.replace('-', "_"), json!({"on": on}), cx);
        }
        // #AOS-34: Troubleshoot. The unit starts the shell again; the
        // windows are the compositor's and stay.
        "restart" if shell.borrow().demo => {}
        "restart" => system::launch("systemctl --user restart arcos-shell.service"),
        other => match other.strip_prefix("page:") {
            Some(page) => settings_open_page(shell, page, cx),
            None => tracing::warn!(value = other, "unknown panel menu entry"),
        },
    }
}

/// #AOS-34: a pick of the desktop's menu, then it closes. The file work
/// runs off the main loop; what fails says so.
fn desktop_menu_pick(shell: &SharedShell, value: &str, cx: &mut App) {
    shell.borrow_mut().feed.set("/desktopMenu", json!({"open": false, "items": []}));
    close(shell, desktop_files::MENU, cx);
    let dir = desktop_files::dir();
    match value {
        "dismiss" => {}
        "backgrounds" | "display" | "desktop" => settings_open_page(shell, value, cx),
        "terminal" => match system::terminal_command() {
            Some(terminal) => person_launch(shell, &format!("cd {} && exec {terminal}", desktop_files::quoted(&dir.to_string_lossy()))),
            None => failed_action(shell, "open", "the terminal", "No terminal is installed.", cx),
        },
        "folder" => desktop_make(shell, "the folder", cx, move || desktop_files::new_folder(&dir)),
        icon if icon.starts_with("file:") => desktop_icons::act(shell, &icon["file:".len()..], cx),
        "paste" => paste_files(shell, dir, cx),
        other => {
            let template = match (other, other.strip_prefix("template:")) {
                ("document", _) => None,
                (_, Some(name)) => match desktop_files::templates().into_iter().find(|t| t.file_name().is_some_and(|n| n == name)) {
                    Some(t) => Some(t),
                    None => return failed_action(shell, "create", "the document", "The template is not there any more.", cx),
                },
                _ => return tracing::warn!(value, "unknown desktop menu entry"),
            };
            desktop_make(shell, "the document", cx, move || desktop_files::new_document(&dir, template.as_deref()));
        }
    }
}

/// Pastes the clipboard's files into `dir` (the desktop, a folder on it).
fn paste_files(shell: &SharedShell, dir: std::path::PathBuf, cx: &mut App) {
    let shell = shell.clone();
    cx.spawn(async move |cx| {
        let pasted = blocking::unblock(move || -> Result<bool, String> {
            let mut ede = control::connect().map_err(|e| e.to_string())?;
            let copied = ede.clipboard_history(None).map_err(|e| e.to_string())?;
            let what = desktop_files::transfer(&copied.items).ok_or("There are no copied files.")?;
            desktop_files::paste(&dir, &what)?;
            // Cut files have moved: they paste only once.
            if what.cut {
                let _ = ede.clipboard_clear(None);
            }
            Ok(what.cut)
        })
        .await;
        match pasted {
            Ok(true) => shell.borrow_mut().files_copied = false,
            Ok(false) => {}
            Err(e) => cx.update(|cx| failed_action(&shell, "paste", "the files", &e, cx)),
        }
    })
    .detach();
}

/// The desktop's menu, open at `point` with `items` (its own, or an icon's).
fn desktop_menu_open(shell: &SharedShell, items: Value, point: ede_protocol::DesktopMenu, cx: &mut App) {
    close(shell, desktop_files::MENU, cx);
    {
        let mut s = shell.borrow_mut();
        s.feed.set("/desktopMenu", json!({"open": true, "items": items}));
        s.desktop_menu = Some(point);
    }
    open_on_demand(shell, desktop_files::MENU, cx);
    refresh(shell, cx);
}

/// Makes something in the desktop folder off the main loop; it stands where
/// the menu was opened, its name ready to type.
fn desktop_make(shell: &SharedShell, thing: &'static str, cx: &mut App, make: impl FnOnce() -> std::io::Result<std::path::PathBuf> + Send + 'static) {
    let (shell, at) = (shell.clone(), shell.borrow().desktop_menu);
    cx.spawn(async move |cx| {
        let made = blocking::unblock(make).await;
        cx.update(|cx| match made {
            Ok(path) => desktop_icons::made(&shell, &path, at, cx),
            Err(e) => failed_action(&shell, "create", thing, &e.to_string(), cx),
        });
    })
    .detach();
}

/// `work` off the main loop; its failure as the action's toast.
fn file_work(shell: &SharedShell, verb: &'static str, thing: &'static str, cx: &mut App, work: impl FnOnce() -> Result<(), String> + Send + 'static) {
    let shell = shell.clone();
    cx.spawn(async move |cx| {
        if let Err(e) = blocking::unblock(work).await {
            cx.update(|cx| failed_action(&shell, verb, thing, &e, cx));
        }
    })
    .detach();
}

/// The file manager's Properties window of `paths`, in front: it runs
/// already and gets no launch token, so its window would open behind.
fn properties(shell: &SharedShell, paths: Vec<std::path::PathBuf>, cx: &mut App) {
    {
        let mut s = shell.borrow_mut();
        let known: Vec<String> = s.windows.iter().map(|w| w.id.to_string()).collect();
        s.focus_next.arm(desktop_files::FILE_MANAGERS, known, Instant::now());
    }
    file_work(shell, "show", "the properties", cx, move || desktop_files::show_properties(&paths));
}

/// #AOS-34: a pick of an app's menu in the start menu; the menu closes
/// where the pick opens a window.
fn app_menu_pick(shell: &SharedShell, app: &str, value: &str, cx: &mut App) {
    let app_id = app.to_string();
    match value {
        "panel" => {
            let pinned = shell.borrow().model.taskbar.pinned.contains(&app_id);
            // The favourites followed the pins until now: they stay as they are.
            favourites_change(shell, |_| {});
            dispatch(shell, if pinned { ShellEvent::TaskbarUnpin { app: app_id } } else { ShellEvent::TaskbarPin { app: app_id } }, cx);
            pins_persist(shell);
        }
        "favourite" => {
            favourites_change(shell, |list| match list.iter().position(|a| a == app) {
                Some(at) => drop(list.remove(at)),
                None => list.push(app_id),
            });
            model_changed(shell, cx);
        }
        "desktop" | "properties" | "uninstall" => {
            let Some(entry) = entry_path(app) else {
                return failed_action(shell, "find", "the app", "It is not installed any more.", cx);
            };
            if value == "desktop" {
                let dir = desktop_files::dir();
                return file_work(shell, "add", "the app to the desktop", cx, move || desktop_files::add_launcher(&dir, &entry).map(|_| ()).map_err(|e| e.to_string()));
            }
            close(shell, "start-menu", cx);
            dispatch(shell, ShellEvent::StartMenuClose, cx);
            if value == "properties" {
                properties(shell, vec![entry], cx);
            } else if let Some(tool) = remove_tool() {
                person_launch(shell, &format!("{tool} {}", desktop_files::quoted(&entry.to_string_lossy())));
            }
        }
        other => tracing::warn!(value = other, "unknown app menu entry"),
    }
}

/// Changes the start menu's favourites and keeps them in the shell's file.
fn favourites_change(shell: &SharedShell, change: impl FnOnce(&mut Vec<String>)) {
    let list = {
        let mut s = shell.borrow_mut();
        let mut list = favourites_of(&s).to_vec();
        change(&mut list);
        s.favourites = Some(list.clone());
        list
    };
    if !shell.borrow().demo {
        settings::persist_shell(json!({"favourites": list}));
    }
}

/// #EDE-253: the compositor's `window.menu` (the window menu opens at its
/// point, placed again when it was open) and `keyboard.layout` (the
/// keyboard applet).
fn menu_event(shell: &SharedShell, kind: &str, data: Value, cx: &mut App) {
    // #EDE-340: the capture loop reads them on its own connection.
    if kind == ede_protocol::events::SCREEN_RUNS {
        shell.borrow().captures.ask(captures::Ask::Screens);
        return;
    }
    // #AOS-5: Email on the ARC.
    if kind == ede_protocol::events::EMAIL_SCREEN {
        let (mailbox, of) = (shell.borrow().mailbox.clone(), shell.clone());
        mail_arc::asked(&mailbox, move || has_mail(&of), cx);
        return;
    }
    if kind == ede_protocol::events::SHORTCUT_RECORDING {
        if let Ok(event) = serde_json::from_value::<ede_protocol::ShortcutRecording>(data) {
            shortcuts_step(shell, |page, table| page.heard(&event, table), cx);
        }
        return;
    }
    if kind == ede_protocol::events::KEYBOARD_LAYOUT {
        let Ok(layouts) = serde_json::from_value::<ede_protocol::KeyboardLayouts>(data) else { return };
        shell.borrow_mut().feed.set("/keyboard", window_menu::keyboard_feed(&layouts));
        refresh(shell, cx);
        return;
    }
    // #AOS-32, #AOS-15: animations, contrast and text size count at once.
    if kind == ede_protocol::events::CONFIG_RELOADED {
        let look = settings::look();
        if look::now(cx) != look {
            look::set(look, cx);
        }
        return;
    }
    // #AOS-15: the compositor has it already, so nothing is reloaded.
    if kind == ede_protocol::events::MAGNIFIER {
        let Ok(now) = serde_json::from_value::<ede_protocol::Magnifier>(data) else { return };
        if let Err(e) = settings::persist_config(&json!({"zoom": now})) {
            failed_action(shell, "save", "the setting", &e, cx);
        }
        return settings_reread(shell, false, cx);
    }
    if kind == ede_protocol::events::INPUT_METHOD_STOPPED {
        if let Ok(method) = serde_json::from_value::<ede_protocol::input_method::InputMethod>(data) {
            failed_action(shell, "start", method.name(), "It did not keep running.", cx);
        }
        return;
    }
    // #AOS-34: a right click on the bare desktop.
    if kind == ede_protocol::events::DESKTOP_MENU {
        let Ok(point) = serde_json::from_value::<ede_protocol::DesktopMenu>(data) else { return };
        let items = desktop_files::menu(&desktop_files::templates(), shell.borrow().files_copied);
        return desktop_menu_open(shell, items, point, cx);
    }
    let Ok(menu) = serde_json::from_value::<ede_protocol::WindowMenu>(data) else { return };
    close(shell, window_menu::DOCUMENT, cx);
    {
        let mut s = shell.borrow_mut();
        s.feed.set("/windowMenu", window_menu::feed(Some(&menu), true));
        s.window_menu = Some(menu);
    }
    open_on_demand(shell, window_menu::DOCUMENT, cx);
    refresh(shell, cx);
}

/// #EDE-253: the window menu's pick, then it closes.
fn window_menu_pick(shell: &SharedShell, value: &str, cx: &mut App) {
    let menu = shell.borrow().window_menu.clone();
    if let Some(menu) = menu.as_ref() {
        let id = menu.window.clone();
        match window_menu::pick(value, menu) {
            Some(window_menu::Pick::Action(action)) => {
                with_ede(shell, |ede| ede.window_action(id, action));
            }
            Some(window_menu::Pick::Workspace(index)) => {
                with_ede(shell, |ede| ede.move_to_workspace(id, index));
            }
            Some(window_menu::Pick::Close) => {
                with_ede(shell, |ede| ede.close_window(id));
            }
            Some(window_menu::Pick::Dismiss) => {}
            None => tracing::warn!(value, "unknown window menu entry"),
        }
    }
    shell.borrow_mut().feed.set("/windowMenu", window_menu::feed(menu.as_ref(), false));
    close(shell, window_menu::DOCUMENT, cx);
}

/// #EDE-253: the keyboard applet's pick: a layout, or Keyboard settings.
fn keyboard_pick(shell: &SharedShell, value: &str, cx: &mut App) {
    if value == "settings" {
        settings_open_page(shell, "keyboard", cx);
        return;
    }
    let Ok(index) = value.parse::<usize>() else { return };
    if let Some(layouts) = with_ede(shell, |ede| ede.set_keyboard_layout(index)) {
        shell.borrow_mut().feed.set("/keyboard", window_menu::keyboard_feed(&layouts));
        refresh(shell, cx);
    }
}

/// #EDE-276: the taskbar button an event or call names: its `key` (the
/// factory taskbar's), else `app` (a document from before #EDE-276; while
/// grouped the key is the app).
fn button_key(args: &Value) -> Option<&str> {
    args.get("key").or_else(|| args.get("app")).and_then(Value::as_str)
}

/// The taskbar's pins, kept in the shell's own file.
fn pins_persist(shell: &SharedShell) {
    let pinned = shell.borrow().model.taskbar.pinned.clone();
    settings::persist_shell(json!({"pinned": pinned}));
}

/// The compositor's window and workspace lists (one round trip each); the
/// person's windows only (#EDE-91).
/// #EDE-225: runs `session` on each connection `connect` makes, for the
/// shell's life: one that drops (`session` returns `true`) or cannot be made
/// is tried again after `sleep` (1 s, doubling to 10 s; back to 1 s once a
/// connection held), said once in the log per outage; `false` (the shell's
/// end of a channel went) ends it.
fn keep_connected<C, E: std::fmt::Display>(what: &str, mut connect: impl FnMut() -> Result<C, E>, mut sleep: impl FnMut(Duration), mut session: impl FnMut(C) -> bool) {
    const FIRST: Duration = Duration::from_secs(1);
    const MOST: Duration = Duration::from_secs(10);
    let mut wait = FIRST;
    let mut said = false;
    loop {
        match connect() {
            Ok(c) => {
                if said {
                    tracing::info!("{what}: connected again");
                }
                (wait, said) = (FIRST, false);
                if !session(c) {
                    return;
                }
                tracing::warn!("{what}: the connection ended; connecting again");
            }
            Err(e) => {
                if !said {
                    tracing::info!("{what}: no connection ({e}); trying again");
                    said = true;
                }
                sleep(wait);
                wait = (wait * 2).min(MOST);
                continue;
            }
        }
        sleep(wait);
    }
}

fn lists(calls: &mut ede_protocol::Client) -> Option<(Vec<ede_protocol::WindowInfo>, Vec<ede_protocol::WorkspaceInfo>)> {
    let windows = ede_protocol::persons(calls.windows().ok()?);
    let workspaces = calls.workspaces().unwrap_or_default();
    Some((windows, workspaces))
}

/// The sample windows of the goldens (`EDE_SHELL_DEMO=1`): three apps, one grouped.
fn demo_windows() -> Vec<ede_protocol::WindowInfo> {
    // #EDE-255: `EDE_SHELL_DEMO_URGENT=<app>` = that app's windows ask for attention.
    let urgent = std::env::var("EDE_SHELL_DEMO_URGENT").unwrap_or_default();
    let w = |id: &str, app: &str, title: &str, focused: bool| ede_protocol::WindowInfo { id: ede_protocol::WindowId::new(id).unwrap(), title: Some(title.into()), app_id: Some(app.into()), x: 0, y: 0, width: 800, height: 600, focused, fullscreen: false, protected: false, x11: false, workspace: 0, minimized: false, maximized: false, sticky: false, urgent: !focused && urgent == app, space: None };
    vec![w("w1", "firefox", "Firefox", false), w("w2", "terminal", "Terminal", true), w("w3", "nemo", "Files", false), w("w4", "firefox", "Exponential — Firefox", false)]
}

/// #ERR-29: a start that cannot go on: an error (a GlitchTip event when
/// diagnostics are on), flushed before the exit skips the guard's drop.
/// `detail` (a path under the person's home) stays on stderr.
fn fail_start(what: &'static str, detail: String) -> ! {
    eprintln!("arcos-shell: {detail}");
    tracing::error!("{what}");
    ede_observability::flush();
    std::process::exit(2);
}

/// #EDE-315: `/clipboard` from the history, the open spaces named.
fn clipboard_feed(shell: &SharedShell) {
    let mut s = shell.borrow_mut();
    let spaces: Vec<(String, String)> = s.spaces.rows().into_iter().map(|r| (r.id, r.title)).collect();
    let value = s.clipboard.feed(&spaces);
    s.feed.set("/clipboard", value);
}

fn clipboard_changed(shell: &SharedShell, cx: &mut App) {
    clipboard_feed(shell);
    refresh(shell, cx);
}

/// #EDE-315: the popup opens: the window that had the keyboard is where
/// Enter pastes (none: Enter copies), the search starts empty.
fn clipboard_opening(shell: &SharedShell) {
    {
        let mut s = shell.borrow_mut();
        let s = &mut *s;
        let target = s.windows.iter().find(|w| w.focused && !w.minimized && !w.protected).map(|w| w.id.clone());
        s.clipboard.popup.paste_available = target.is_some();
        s.clipboard.target = target;
        s.clipboard.popup.announce.clear();
        s.clipboard.popup.qr = None;
        s.clipboard.popup.confirming_clear = false;
        s.clipboard.popup.set_query(&s.clipboard.history, "");
    }
    clipboard_feed(shell);
}

/// #EDE-315: entry `id` becomes the person's clipboard; `paste` = then
/// into the window that had the keyboard (the popup closes first, the
/// window takes the keyboard back, Ctrl+V).
fn clipboard_put(shell: &SharedShell, id: u64, paste: bool, cx: &mut App) {
    let Some(items) = shell.borrow().clipboard.items(id) else { return };
    let Some(serial) = with_ede(shell, |ede| ede.clipboard_set(items, false)) else {
        failed_action(shell, "copy", "the entry", "the compositor did not take it", cx);
        return;
    };
    let target = {
        let mut s = shell.borrow_mut();
        s.clipboard.own_serial = Some(serial);
        s.clipboard.popup.announce = if paste { "Pasted".into() } else { "Copied".into() };
        s.clipboard.target.clone()
    };
    match (paste, target) {
        (true, Some(target)) => {
            close(shell, clipboard::POPUP, cx);
            let shell = shell.clone();
            cx.spawn(async move |cx| {
                // The popup's keyboard grab ends with its window.
                cx.background_executor().timer(Duration::from_millis(120)).await;
                cx.update(|_| {
                    with_ede(&shell, |ede| {
                        use ede_protocol::InputEvent::{Key, Keysym};
                        ede.focus(target)?;
                        ede.input(Key { key: 29, pressed: true })?;
                        ede.input(Keysym { keysym: 0x76, pressed: true })?;
                        ede.input(Keysym { keysym: 0x76, pressed: false })?;
                        ede.input(Key { key: 29, pressed: false })
                    });
                });
            })
            .detach();
        }
        _ => clipboard_changed(shell, cx),
    }
}

/// #EDE-315: a key in the popup (Up, Down, Enter, Ctrl+C, Delete, Escape).
fn clipboard_key(shell: &SharedShell, key: ede_clipboard::Key, cx: &mut App) {
    let command = {
        let mut s = shell.borrow_mut();
        let s = &mut *s;
        let command = s.clipboard.popup.key(&mut s.clipboard.history, key);
        if key == ede_clipboard::Key::Delete {
            s.clipboard.sweep_pictures();
            s.clipboard.save();
        }
        command
    };
    match command {
        ede_clipboard::PopupCommand::Paste(id) => clipboard_put(shell, id, true, cx),
        ede_clipboard::PopupCommand::Copy(id) => clipboard_put(shell, id, false, cx),
        ede_clipboard::PopupCommand::Close => close(shell, clipboard::POPUP, cx),
        ede_clipboard::PopupCommand::None => clipboard_changed(shell, cx),
    }
}

/// #EDE-315: the popup's keys while it has the keyboard; `true` = the key is the popup's.
fn clipboard_keystroke(shell: &SharedShell, window: gpui::AnyWindowHandle, key: &str, control: bool, cx: &mut App) -> bool {
    let Ok(s) = shell.try_borrow() else { return false };
    if !s.surfaces.region(clipboard::POPUP).is_some_and(|r| gpui::AnyWindowHandle::from(r.handle) == window) {
        return false;
    }
    let query_empty = s.clipboard.popup.query.is_empty();
    drop(s);
    let key = match (key, control) {
        ("up", false) => ede_clipboard::Key::Up,
        ("down", false) => ede_clipboard::Key::Down,
        ("enter", false) => ede_clipboard::Key::Enter,
        ("c", true) => ede_clipboard::Key::Copy,
        // In the search box Delete is the text's while it holds any.
        ("delete", false) if query_empty => ede_clipboard::Key::Delete,
        ("escape", false) => ede_clipboard::Key::Escape,
        _ => return false,
    };
    let shell = shell.clone();
    cx.defer(move |cx| clipboard_key(&shell, key, cx));
    true
}

/// #EDE-315: `ede_clipboard {action, id?, value?}`.
fn clipboard_press(shell: &SharedShell, args: &Value, cx: &mut App) {
    let id = args.get("id").and_then(|v| v.as_u64().or_else(|| v.as_str().and_then(|s| s.parse().ok())));
    let action = args.get("action").and_then(Value::as_str).unwrap_or("");
    match action {
        "activate" => {
            let (id, paste) = {
                let s = shell.borrow();
                (id.or(s.clipboard.popup.selected), s.clipboard.popup.paste_available)
            };
            if let Some(id) = id {
                clipboard_put(shell, id, paste, cx);
            }
            return;
        }
        "clear_confirm" => {
            let report = {
                let mut s = shell.borrow_mut();
                let s = &mut *s;
                let mut open: Vec<String> = vec![clipboard::PERSON.to_string()];
                open.extend(s.spaces.list.iter().map(|sp| sp.id.to_string()));
                let report = s.clipboard.popup.confirm_clear(&mut s.clipboard.history, &open);
                s.clipboard.sweep_pictures();
                s.clipboard.save();
                report
            };
            // Each desk's selection goes too, so nothing comes back.
            for space in &report.spaces {
                with_ede(shell, |ede| ede.clipboard_clear(clipboard::space_of(space)));
            }
            tracing::info!(entries = report.entries, spaces = report.spaces.len(), "clipboard history cleared");
        }
        _ => {
            let mut s = shell.borrow_mut();
            let s = &mut *s;
            let (history, popup) = (&mut s.clipboard.history, &mut s.clipboard.popup);
            let saved = match (action, id) {
                ("pin", Some(id)) => popup.toggle_pin(history, id),
                ("delete", Some(id)) => popup.delete(history, id),
                ("qr", Some(id)) => {
                    popup.show_qr(history, Some(id));
                    false
                }
                ("qr_close", _) => {
                    popup.show_qr(history, None);
                    false
                }
                ("clear", _) => {
                    popup.ask_clear();
                    false
                }
                ("clear_cancel", _) => {
                    popup.confirming_clear = false;
                    false
                }
                ("scope", _) => {
                    let value = args.get("value").and_then(Value::as_str).filter(|v| !v.is_empty() && *v != "all").map(String::from);
                    popup.set_scope(history, value);
                    false
                }
                (other, _) => {
                    tracing::warn!(action = other, "unknown clipboard action");
                    false
                }
            };
            if saved {
                s.clipboard.sweep_pictures();
                s.clipboard.save();
            }
        }
    }
    clipboard_changed(shell, cx);
}

/// Plain text onto the person's clipboard.
fn clipboard_text(shell: &SharedShell, text: &str) {
    let items = ["text/plain;charset=utf-8", "text/plain", "UTF8_STRING", "STRING", "TEXT"].iter().map(|m| ede_protocol::ClipboardItem { mime: m.to_string(), data: text.as_bytes().to_vec() }).collect();
    with_ede(shell, |ede| ede.clipboard_set(items, false));
}

fn main() {
    // A crash-monitor process (ede-observability) runs and exits here.
    ede_observability::run_crash_monitor_if_requested();
    choose::run_if_asked();
    ede_dirs::link_at_start();
    // `connect`, `--help` and bad arguments end here, before diagnostics.
    let options = parse_args();
    // #EDE-172 (P4): the channel the compositor's session started this
    // shell with, before any thread or the crash monitor starts.
    if let Err(e) = control::take() {
        eprintln!("arcos-shell: {e}");
        std::process::exit(2);
    }
    // #ERR-29: the compositor's diagnostics (panics, errors, native
    // crashes), tagged `shell`; stdout is the supervisor's frame lines. The
    // person's chats, notifications and accounts pass through here: a
    // report says where a line was logged, never what it said.
    let _diagnostics = ede_observability::init_with("shell", "info", ede_observability::Output::Stderr, ede_observability::Trail::Places);
    ede_observability::watch_native_crashes("shell");
    let dir = ede_ui::default_dir();
    let (ui, initial) = match Runtime::open_readonly(&dir) {
        Ok(opened) => opened,
        Err(e) => fail_start("the ui directory could not be opened", format!("{}: {e}", dir.display())),
    };
    let ui = Arc::new(Mutex::new(ui));
    let (changes_tx, changes_rx) = mpsc::channel::<Vec<Change>>();
    let watcher = match ede_ui::watch(ui.clone(), move |changes| {
        let _ = changes_tx.send(changes);
    }) {
        Ok(w) => w,
        Err(e) => fail_start("the ui directory could not be watched", format!("watch {}: {e}", dir.display())),
    };
    let demo = std::env::var_os("EDE_SHELL_DEMO").is_some_and(|v| !v.is_empty() && v != "0");
    // #AOS-5: the person's apps folder, for an app saved while the shell runs.
    let (apps_tx, apps_rx) = mpsc::channel::<()>();
    let apps_watcher = (!demo || std::env::var_os("EDE_APPS_DIR").is_some()).then(|| {
        let dir = engine::apps_dir();
        std::fs::create_dir_all(&dir)?;
        ede_ui::watch_dir(&dir, |_, path| engine::is_package_file(path), move || {
            let _ = apps_tx.send(());
        })
    });
    let apps_watcher = apps_watcher.and_then(|w| w.map_err(|e| tracing::warn!("the apps folder is not watched: {e}")).ok());

    // Window events and hotkeys from the compositor on their own connection.
    let (windows_tx, windows_rx) = mpsc::channel::<(Vec<ede_protocol::WindowInfo>, Vec<ede_protocol::WorkspaceInfo>)>();
    let (hotkeys_tx, hotkeys_rx) = mpsc::channel::<(String, i64)>();
    // #EDE-253: `window.menu` and `keyboard.layout` (and the layouts at each connect).
    let (menus_tx, menus_rx) = mpsc::channel::<(String, Value)>();
    let (outputs_tx, outputs_rx) = mpsc::channel::<()>();
    // #EXP-2024: the session's lock (the capture loop stops while it holds).
    let (locks_tx, locks_rx) = mpsc::channel::<bool>();
    // #EDE-225: a connection that drops (a read failed, the compositor's
    // socket went) is connected again, as the services thread does: the
    // shell never draws on without its hotkeys and its window list.
    std::thread::Builder::new()
        .name("ede-shell-events".into())
        .spawn(move || {
            let connect = || -> Result<_, ede_protocol::Error> { Ok((control::connect()?, control::connect()?)) };
            let mut again = false;
            keep_connected("the ede-protocol events", connect, std::thread::sleep, |(mut events, mut calls): (ede_protocol::Client, ede_protocol::Client)| {
                if !demo {
                    if let Some(list) = lists(&mut calls) {
                        if windows_tx.send(list).is_err() {
                            return false;
                        }
                    }
                    // #EDE-253: the keyboard applet's layouts as they are now
                    // (an older compositor answers none: the applet stays hidden).
                    if let Ok(layouts) = calls.keyboard_layouts() {
                        if menus_tx.send((ede_protocol::events::KEYBOARD_LAYOUT.to_string(), serde_json::to_value(layouts).unwrap_or_default())).is_err() {
                            return false;
                        }
                    }
                }
                // The outputs may have changed while it was away.
                if std::mem::replace(&mut again, true) && outputs_tx.send(()).is_err() {
                    return false;
                }
                if events.subscribe().is_err() {
                    return true;
                }
                while let Ok(event) = events.next_event() {
                    // #EDE-91: an agent space's windows and outputs are not the person's.
                    if !ede_protocol::is_persons_event(&event) {
                        continue;
                    }
                    if event.kind == ede_protocol::events::SESSION_LOCKED || event.kind == ede_protocol::events::SESSION_UNLOCKED {
                        if locks_tx.send(event.kind == ede_protocol::events::SESSION_LOCKED).is_err() {
                            return false;
                        }
                    } else if event.kind == ede_protocol::events::HOTKEY {
                        if let Some(name) = event.data.get("name").and_then(Value::as_str) {
                            if hotkeys_tx.send((name.to_string(), event.at)).is_err() {
                                return false;
                            }
                        }
                    } else if event.kind == ede_protocol::events::WINDOW_MENU || event.kind == ede_protocol::events::DESKTOP_MENU || event.kind == ede_protocol::events::KEYBOARD_LAYOUT || event.kind == ede_protocol::events::SCREEN_RUNS || event.kind == ede_protocol::events::SHORTCUT_RECORDING || event.kind == ede_protocol::events::INPUT_METHOD_STOPPED || (!demo && (event.kind == ede_protocol::events::EMAIL_SCREEN || event.kind == ede_protocol::events::CONFIG_RELOADED || event.kind == ede_protocol::events::MAGNIFIER)) {
                        if menus_tx.send((event.kind.clone(), event.data.clone())).is_err() {
                            return false;
                        }
                    } else if event.kind.starts_with("output.") {
                        if outputs_tx.send(()).is_err() {
                            return false;
                        }
                    } else if !demo && (event.kind.starts_with("window.") || event.kind.starts_with("workspace.")) {
                        if let Some(list) = lists(&mut calls) {
                            if windows_tx.send(list).is_err() {
                                return false;
                            }
                        }
                    }
                }
                true
            });
        })
        .expect("the events thread");
    // #EDE-315: every desk's copies, read as they are made (the goldens' too:
    // their compositor is a headless one of their own).
    let (clipboard_tx, clipboard_rx) = mpsc::channel::<clipboard::Read>();
    clipboard::follow(clipboard_tx);
    // #EDE-314: THE widgets' sampler, and the answers of a colour pick and a weather fetch.
    let (asked_tx, asked_rx) = mpsc::channel();
    let (samples_tx, samples_rx) = mpsc::channel::<ede_widgets::Snapshot>();
    readings::sample(asked_rx, samples_tx);
    let (picked_tx, picked_rx) = mpsc::channel::<widgets::Picked>();
    let (weather_tx, weather_rx) = mpsc::channel::<readings::Fetched>();
    // #AOS-26: a change in the desktop folder.
    let (desktop_tx, desktop_rx) = mpsc::channel::<()>();
    // #EDE-227: while eDE's component runs as the session's helper, the
    // person's own app entries (the AppImage's, exp-desktop's) stay out of
    // the start menu, its search, the favourites and the pins: one Exponential.
    let scanned = if demo { apps::Scan { apps: apps::demo(), standalone: Vec::new() } } else { apps::scan_in(&apps::data_dirs(), component_runs()) };
    let standalone = scanned.standalone;
    tracing::info!(?standalone, "the person's own app entries left out for the component");
    let mut installed = scanned.apps;
    // One "Files": the file manager's own entry, whose windows it names.
    let has_files = !demo && desktop_files::file_manager(&installed).is_some();
    apps::tell_apart(&mut installed);
    installed.extend(builtin_apps(demo).into_iter().filter(|a| !has_files || a.id.trim_end_matches(".desktop") != FILES_APP));
    // #VAPP-273: the apps on the Engine: the factory ones, then the person's
    // (the goldens: with EDE_APPS_DIR, or the shipped widgets for [`demo_widgets`]).
    let engine_apps = match demo && std::env::var_os("EDE_APPS_DIR").is_none() {
        true if demo_widgets() => engine::scan(&engine::factory_apps_dir()).into_iter().filter(|a| a.reads_system()).collect(),
        true => Vec::new(),
        false => engine::scan_installed(&engine::factory_apps_dir(), &engine::apps_dir()),
    };
    installed.extend(engine_apps.iter().filter(|a| !a.reads_system()).map(engine::launcher_entry));
    installed.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    tracing::info!(apps = installed.len(), engine_apps = engine_apps.len(), demo, "desktop entries");
    // #EXP-2024: THE capture loop (the windows' thumbnails, the agent spaces,
    // their list) on its own thread and connection, for the shell's life.
    let captures_shared = Arc::new(captures::Shared::default());
    let (captures_tx, captures_rx) = mpsc::channel::<captures::Out>();
    {
        let shared = captures_shared.clone();
        std::thread::Builder::new()
            .name("ede-shell-captures".into())
            .spawn(move || captures::run(control::connect, &shared, &captures_tx))
            .expect("the capture thread");
    }
    // The hosted popups of every surface (VAPP-281).
    let (hosted_tx, hosted_rx) = mpsc::channel::<HostedReport>();
    // The services data source: every domain's snapshot, then its changes.
    // #EDE-172 (P13): through the compositor when it runs the daemon
    // ([`control::services`]); a daemon that ends and starts again is
    // connected to again.
    let (services_tx, services_rx) = mpsc::channel::<(String, Value)>();
    if !demo {
        std::thread::Builder::new()
            .name("ede-shell-services".into())
            .spawn(move || {
                let mut wait = Duration::from_secs(1);
                let mut said = false;
                loop {
                    // The daemon may start after the shell, or start again.
                    let mut client = match control::services() {
                        Ok(c) => c,
                        Err(e) => {
                            if !said {
                                tracing::info!("no services daemon yet ({e}): /services waits for it");
                                said = true;
                            }
                            std::thread::sleep(wait);
                            wait = (wait * 2).min(Duration::from_secs(10));
                            continue;
                        }
                    };
                    (wait, said) = (Duration::from_secs(1), false);
                    // Subscribed first (#EDE-135): a change during the gets waits
                    // on the stream instead of reaching nobody.
                    if client.subscribe().is_ok() {
                        let domains: Vec<String> = client.call(json!({"op": "list"})).ok().and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default();
                        for d in &domains {
                            if let Ok(snapshot) = client.get(d) {
                                let _ = services_tx.send((d.clone(), snapshot));
                            }
                        }
                        while let Ok(event) = client.next_event() {
                            if let (Some(d), Some(s)) = (event["domain"].as_str(), event.get("snapshot")) {
                                if services_tx.send((d.to_string(), s.clone())).is_err() {
                                    return;
                                }
                            }
                        }
                    }
                    tracing::info!("the services connection ended; connecting again");
                    std::thread::sleep(wait);
                }
            })
            .expect("the services thread");
    }
    // Notifications and tray changes from the session bus.
    let (dbus_tx, dbus_rx) = mpsc::channel::<dbus::Event>();
    let dbus = if demo { None } else { dbus::Dbus::start(dbus_tx, clock::time) };
    // #EDE-56: the Local desktops (the machine's index, #EDE-65; eDE's old one beside compositor.toml is imported once), the
    // shared accounts and their teams; Connect Exponential's threads and the
    // scheme handler's forwarded URLs.
    let config_dir = settings::config_path().parent().map(|p| p.to_path_buf()).unwrap_or_else(|| std::path::PathBuf::from("."));
    let workspaces = match accounts::Workspaces::open(&config_dir, demo) {
        Ok(w) => w,
        Err(e) => fail_start("the desktops and accounts could not be opened", e.to_string()),
    };
    // #EDE-238: no sync of its own: the holder's store, watched.
    let team_deltas = workspaces.deltas();
    let account_changes = workspaces.account_changes();
    let (connect_tx, connect_rx) = mpsc::channel::<connect::Event>();
    let (urls_tx, urls_rx) = mpsc::channel::<String>();
    let (connect_open_tx, connect_open_rx) = mpsc::channel::<()>();
    let (signed_out_tx, signed_out_rx) = mpsc::channel::<(String, Option<api::users::Left>)>();
    if !demo {
        connect::listen_urls(urls_tx);
        connect::listen_open(connect_open_tx);
    }
    let connect = connect::Connect::new(workspaces.auth.clone(), connect_tx);
    let (share_tx, share_rx) = mpsc::channel::<share::Event>();
    let share = share::Share::new(share_tx);
    // #EDE-237: the holder's page windows (their icons and titles).
    let (holder_windows_tx, holder_windows_rx) = mpsc::channel::<holder_windows::HolderWindows>();
    // #EDE-258: the start menu's tree, recents and Assistant.
    let (holder_feeds_tx, holder_feeds_rx) = mpsc::channel::<holder_feeds::HolderFeeds>();
    // #EDE-267: the Voice tray's board (its own long poll: the call's level ticks).
    let (voice_tx, voice_rx) = mpsc::channel::<Value>();
    // #EXP-2939: the device popup's rows (its own long poll while it is open).
    let (computer_tx, computer_rx) = mpsc::channel::<Value>();
    let (computer_watch, computer_watched) = mpsc::channel::<bool>();
    // #EDE-360: the Assistant's chat (its own long poll while its window is open).
    let (chat_tx, chat_rx) = mpsc::channel::<Value>();
    let (chat_watch, chat_watched) = mpsc::channel::<Option<String>>();
    // #EDE-359: the holder page System Settings shows (its long poll starts
    // when a module opens it).
    let (holder_doc_tx, holder_doc_rx) = mpsc::channel::<holder_docs::Landed>();
    if !demo {
        assistant_chat::follow(chat_watched, chat_tx.clone());
        holder_windows::follow(holder_windows_tx);
        holder_feeds::follow(holder_feeds_tx);
        voice_tray::follow(voice_tx);
        computer_rows::follow(computer_watched, computer_tx.clone());
    }

    // #EXP-2427: the shell's genUI never draws the phone density.
    eui_core::conditions::set_default_form_factor(Some(eui_core::conditions::FormFactor::Wide));

    // #EXP-2555: the panel's UI thread above same-weight work in its scope
    // (rtkit; threads it spawns from here on start at nice 0).
    thread_priority::ui();
    gpui_platform::application().with_assets(assets::Assets).run(move |cx: &mut App| {
        // #EDE-172 (P4): gpui's Wayland connection did its first roundtrip.
        control::refuse_ptrace();
        gpui_component::init(cx);
        // A golden never moves: a spinner or a shimmer caught at another
        // phase is another picture.
        look::start(if demo { look::Look { still: true, ..Default::default() } } else { settings::look() }, cx);
        // #EXP-2555: the IDE's caret (`theme::CARET`): blinks, then stays
        // solid after 10 s without an edit or a move. #EDE-302: each
        // phase [`CARET_BLINK_MS`]; every keystroke or caret move keeps it
        // solid (the blink restarts after the typing pause).
        gpui_component::Theme::update(cx, |theme| theme.cursor_blink = gpui_component::input::CursorBlink::blinking(Duration::from_millis(CARET_BLINK_MS)).with_idle_timeout(Duration::from_secs(10)));
        let _ = cx.text_system().add_fonts(assets::fonts());
        // #EDE-65: the IDE's colours: the sidebar on the ground, no Sidebar fill.
        // #EDE-235: the theme the ui directory holds (its last good
        // theme.json; the factory ships the Rerusted one), followed live.
        let theme = shell_theme(ui.lock().unwrap_or_else(|p| p.into_inner()).theme());
        // Marked text in a field: the shell's own ink, readable on its dark ground.
        if let Some(mark) = eui_gpui::paint::parts::theme_color(Some(&theme), eui_core::theme::Mode::Dark, "primary") {
            gpui_component::Theme::update(cx, |theme| theme.selection = mark.opacity(0.3));
        }
        let mut feed = Feed::new();
        clock::set_hours(settings_pages::clock_hours());
        feed.set("/time", json!(clock::time()));
        feed.set("/date", json!(clock::date()));
        feed.set("/dateText", clock::date_text());
        feed.set("/windows", json!([]));
        feed.set("/apps", Value::Array(apps::filter(&installed, "")));
        feed.set("/query", json!(""));
        feed.set("/switcher", json!({"windows": []}));
        feed.set("/previews", json!({"app": null, "windows": []}));
        feed.set("/thumbnails", json!({}));
        feed.set("/osd", json!({"icon": "media-volume-up", "level": 0, "label": ""}));
        feed.set("/config", settings::config_json());
        if !demo {
            applets::set(applets::Applets::open(&settings::shell_json()));
        }
        feed.set("/pages", settings_pages::pages_json());
        feed.set("/shortcuts", shortcuts_page::Page::default().feed(&settings::read_table()));
        feed.set("/extensions", if demo { extensions_page::demo_feed(&std::env::var("EDE_SHELL_EXTENSIONS").unwrap_or_default()) } else { extensions_page::Page::default().feed(&[]) });
        feed.set("/user", settings::user_json());
        feed.set("/notifications", json!({"toasts": [], "list": [], "count": 0}));
        feed.set("/needsYou", json!({"count": 0, "rows": []}));
        feed.set("/spaces", json!({"count": 0, "rows": []}));
        feed.set("/agentSpaces", json!({"open": false}));
        // The goldens open the Agent spaces list through its bound `open`.
        let demo_spaces = spaces::demo_mode().filter(|_| demo);
        feed.set("/spacesList", json!({"open": demo_spaces.as_deref() == Some("list")}));
        feed.set("/voice", if demo { voice_tray::demo().unwrap_or_else(voice_tray::hidden) } else { voice_tray::hidden() });
        // #EDE-253: the goldens' window menu (open) and, with
        // EDE_SHELL_DEMO_KEYBOARD=1 (`open`: its menu open), two keyboard layouts.
        if demo {
            feed.set("/windowMenu", window_menu::feed(Some(&window_menu::demo_menu()), true));
            feed.set("/desktopMenu", json!({"open": true, "items": desktop_files::menu(&["Meeting notes.odt".into(), "Budget.ods".into()], true)}));
            let keyboard = std::env::var("EDE_SHELL_DEMO_KEYBOARD").unwrap_or_default();
            if keyboard == "1" || keyboard == "open" {
                let mut value = window_menu::keyboard_feed(&window_menu::demo_keyboard());
                value["open"] = json!(keyboard == "open");
                feed.set("/keyboard", value);
            }
        }
        feed.set("/connecting", connect.feed());
        feed.set("/accounts", workspaces.accounts_json());
        feed.set("/account", json!({"signingOut": false}));
        let installs = session_account::Installs::default();
        feed.set("/installs", installs.feed());
        feed.set("/updating", json!(std::env::var("EDE_SHELL_UPDATING").ok().filter(|_| demo).unwrap_or_default()));
        feed.set("/sharing", settings_pages::demo_sharing().unwrap_or_else(|| share.feed()));
        if demo {
            feed.set("/osd", json!({"icon": "media-volume-down", "level": 45, "label": "45%"}));
            // #EDE-252: the demo's tray items, the first with a menu.
            let network = dbus::TrayItem {
                service: "demo/network".into(),
                title: "Network".into(),
                status: "Active".into(),
                icon: String::new(),
                menu: [(1, "Connect to Wi-Fi", None, false), (2, "Airplane mode", Some(false), false), (3, "", None, true), (4, "Settings…", None, false)]
                    .into_iter()
                    .map(|(id, label, checked, separator)| dbus::MenuEntry { id, label: label.into(), enabled: true, separator, checked, depth: 0, submenu: false })
                    .collect(),
                item_is_menu: true,
            };
            let sound = dbus::TrayItem { service: "demo/sound".into(), title: "Sound".into(), status: "Active".into(), icon: String::new(), menu: Vec::new(), item_is_menu: false };
            feed.set("/tray", json!([network.to_json(), sound.to_json()]));
            feed.set("/services", settings::demo_services());
            feed.set("/outputs", Value::Array(settings::demo_outputs(None)));
            feed.set("/outputsOff", json!([]));
        } else {
            feed.set("/tray", json!([]));
            // Before the daemon answers (or without one): each applet says so.
            feed.set("/services", json!({"network": {"available": false, "reason": ""}, "bluetooth": {"available": false, "reason": ""}}));
            feed.set("/outputs", json!([]));
            feed.set("/outputsOff", json!([]));
        }
        // The model: the pins from the shell's own file (the demo: fixed pins).
        let mut model = ShellState::default();
        let saved = if demo { json!({"pinned": ["firefox", "nemo", "org.gnome.Calculator"]}) } else { settings::shell_json() };
        for app in saved.get("pinned").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str) {
            model = reduce(&model, &ShellEvent::TaskbarPin { app: saved_as(&installed, app, &standalone) });
        }
        // #EDE-276: Group windows by application (on unless the file says off; on in the demo).
        let grouped = if demo { true } else { saved.get("grouped").and_then(Value::as_bool).unwrap_or(true) };
        model = reduce(&model, &ShellEvent::TaskbarGrouped { grouped });
        // #EXP-2782: the Local desktops; the login when signed in (no team
        // current), else the index's current desktop open.
        model = reduce(&model, &ShellEvent::LocalSet { desktops: workspaces.local_list() });
        model = reduce(&model, &ShellEvent::LocalClose);
        if let Some(open) = workspaces.start_open() {
            model = reduce(&model, &ShellEvent::LocalOpen { id: open.clone() });
            // A start on a Local desktop: a running Exponential app opens it too.
            if !demo {
                accounts::ide_send(&accounts::local_deep_link(&open));
            }
        }
        let menu_apps: Vec<StartMenuApp> = installed.iter().map(apps::App::start_menu_app).collect();
        let favourites: Option<Vec<String>> = saved.get("favourites").and_then(Value::as_array).map(|list| list.iter().filter_map(Value::as_str).map(|app| saved_as(&installed, app, &standalone)).collect());
        feed.set("/shell", uicore_data::shell_feed(&model, &menu_apps, favourites.as_ref().unwrap_or(&model.taskbar.pinned)));
        let applets = applets_json(feed.get("/services").unwrap_or(&Value::Null));
        feed.set("/applets", applets);
        // #EDE-293: the device button and its applet from the first frame
        // (a popup opened at start anchors at a button already laid out).
        let device = if demo { device_applet::demo(now_ms()) } else { device_applet::Device::default() };
        feed.set("/device", device_applet::feed(&device, now_ms(), false, demo && computer_rows::demo_arc_only()));
        feed.set("/computer", if demo { computer_rows::demo() } else { computer_rows::feed(&Value::Null) });

        let shell_cell: Rc<RefCell<Option<SharedShell>>> = Rc::new(RefCell::new(None));
        let holder_doc: holder_docs::Shared = Rc::default();
        let composer_doc: holder_docs::Shared = Rc::default();
        let wizard_doc: holder_docs::Shared = Rc::default();
        let page_docs: PageDocs = Rc::default();
        // #AOS-3: the placed widgets; a setup from before the slots keeps its own.
        let placed = {
            // The goldens': CPU, RAM, temperature and GPU, placed before the slots.
            let old = json!({"widgets": {"zones": [{"id": "right", "widgets": [{"id": "cpu-1", "kind": "cpu"}, {"id": "ram-1", "kind": "ram"}, {"id": "temp-1", "kind": "temp"}, {"id": "gpu-1", "kind": "gpu"}]}]}});
            let demo_widgets = demo_widgets() && std::env::var("EDE_SHELL_DEMO_WIDGETS").is_ok_and(|v| v == "1");
            let slots = slots::Slots::open(if demo_widgets { &old } else { &saved }, demo_widgets || (!demo && first_run::ran_before(&config_dir)));
            if !demo && saved.get("slots").is_none() {
                settings::persist_shell(slots.saved());
            }
            widgets::Widgets::new(slots)
        };
        let plugin_for: uicore_gpui::PluginFor = {
            let cell = shell_cell.clone();
            let hosted_tx = hosted_tx.clone();
            let holder_doc = holder_doc.clone();
            let composer_doc = composer_doc.clone();
            let wizard_doc = wizard_doc.clone();
            let page_docs = page_docs.clone();
            let widgets = placed.clone();
            Rc::new(move |document: &str| {
                let shell = cell.borrow().clone().expect("the shell exists before a surface opens");
                Rc::new(Host { shell, document: document.to_string(), holder_doc: holder_doc.clone(), composer_doc: composer_doc.clone(), wizard_doc: wizard_doc.clone(), page_docs: page_docs.clone(), widgets: widgets.clone(), hosted_tx: hosted_tx.clone() }) as Rc<dyn HostPlugin>
            })
        };
        let on_frame: uicore_gpui::OnFrame = Rc::new(|name, digest| println!("{}", FrameLine::line_for_digest(name, digest)));
        let host: Box<dyn uicore_gpui::ShellHost> = if options.windowed { Box::new(WindowedHost) } else { Box::new(LayerShellHost::default()) };
        let mut surfaces = Surfaces::new(host, theme, plugin_for, on_frame, "at.exponential.ede.shell");
        surfaces.set_dialogs(&[connect::DOCUMENT, LOGOUT_DOCUMENT, composer::DOCUMENT, first_run::DOCUMENT]);
        // #EDE-316: the person-only snapshots reach the built-in documents alone.
        surfaces.withhold(person_only::ROOT, Rc::new(person_only::sees));
        let shell: SharedShell = Rc::new(RefCell::new(Shell {
            options,
            ui: ui.clone(),
            surfaces,
            feed,
            model,
            ede: control::connect().ok(),
            apps: installed.clone(),
            installed,
            menu_apps,
            x11_hints: Default::default(),
            windows: Vec::new(),
            thumbnails: HashMap::new(),
            holder_windows: Default::default(),
            // #EDE-258: the goldens' menu draws the draft's sample tree.
            holder_feeds: if demo { holder_feeds::demo() } else { Default::default() },
            menu_files: Arc::new(if demo { menu_files::demo() } else { menu_files::Files::default() }),
            chat: {
                let mut chat = assistant_chat::Chat::default();
                if demo {
                    chat.accept(assistant_chat::demo());
                }
                chat
            },
            chat_watch,
            chat_tx,
            chat_composer: Value::Null,
            local_tree: if demo { holder_feeds::demo_local() } else { Vec::new() },
            captures: captures_shared,
            spaces: demo_spaces.as_deref().map(spaces::Spaces::demo).unwrap_or_default(),
            locked: false,
            first_output: None,
            display_confirm: Default::default(),
            identify: Default::default(),
            display_refused: 0,
            display_layout: Default::default(),
            urgent_since: HashMap::new(),
            flash_ticking: false,
            person_outputs: Vec::new(),
            layers_opened: HashMap::new(),
            osd_until: None,
            window_menu: demo.then(window_menu::demo_menu),
            desktop_menu: demo.then_some(ede_protocol::DesktopMenu { x: 240, y: 160 }),
            files_copied: false,
            desktop_icons: Default::default(),
            desktop_shown: desktop_icons::Shown::of(&saved),
            desktop_changed: desktop_tx,
            favourites,
            popups_opened: HashMap::new(),
            popup_rooms: HashMap::new(),
            window_buttons: Vec::new(),
            previews_pressed: None,
            buttons_due: 0,
            switcher_generation: 0,
            notifications: Notifications {
                // The goldens: two desktop notifications (the first toasting) between the demo inbox's entries.
                demo: if demo {
                    let now = now_ms();
                    vec![
                        (now - 2 * 60_000, json!({"id": 1, "app": "Thunderbird", "summary": "Release notes for 1.4", "body": "Danny: the M1 demo runs on Friday, bring the VM.", "icon": "", "actions": [{"key": "open", "label": "Open"}, {"key": "archive", "label": "Archive"}], "urgency": 1, "at": "11:58"})),
                        (now - 20 * 60_000, json!({"id": 2, "app": "Software", "summary": "Updates installed", "body": "12 packages were updated.", "icon": "", "actions": [], "urgency": 0, "at": "11:40"})),
                    ]
                } else {
                    Vec::new()
                },
                ..Notifications::default()
            },
            needs_you: Vec::new(),
            tray_gate: off_loop::Gate::default(),
            demo,
            // The demo toasts only through `--open notifications`.
            started_ms: if demo { i64::MAX / 2 } else { now_ms() },
            dbus,
            tray: Vec::new(),
            workspaces,
            connect,
            first_run: first_run::Wizard::default(),
            installs,
            device: if demo { device_applet::demo(now_ms()) } else { Default::default() },
            device_id: None,
            device_pending: Default::default(),
            device_arc: Default::default(),
            signing_out: None,
            signed_out_tx,
            share,
            local: None,
            // #EDE-65: the team picked last, once its account's teams are listed.
            engine_on: None,
            engine: None,
            engine_seats: engine::exposes::seats(Vec::new()),
            launches: system::LaunchGuard::default(),
            focus_next: system::FocusNext::default(),
            engine_apps: Vec::new(),
            holder_apps: Vec::new(),
            engine_login: None,
            issue_index: Arc::new(Vec::new()),
            issue_hits: Vec::new(),
            issue_search: 0,
            menu_selection: start_menu::Selection::default(),
            shortcuts: Default::default(),
            extensions: Default::default(),
            settings_nav: {
                let mut nav = system_settings::Nav::probe(demo);
                // The goldens: `EDE_SHELL_SETTINGS_PAGE=<module>` opens on that module.
                if let Some(module) = settings_pages::demo_module() {
                    nav.step(&uicore_model::settings::SettingsEvent::Link { target: module });
                    if let Some(page) = settings_pages::demo_doc_page() {
                        // A tab's page is picked as its tab (#AOS-1: Coding
                        // CLIs signed out), any other opens inside it.
                        let tab = page.trim_start_matches("settings:");
                        let is_tab = uicore_model::settings::settings_modules().iter().any(|m| m.id == nav.state.module && m.tabs.iter().any(|t| t.value == tab));
                        if is_tab {
                            nav.step(&uicore_model::settings::SettingsEvent::Tab { value: tab.into() });
                        } else {
                            nav.go(&page);
                        }
                    }
                }
                nav
            },
            time_changes: Vec::new(),
            holder_doc: holder_doc.clone(),
            holder_doc_tx,
            composer_doc,
            wizard_doc,
            page_docs,
            composer_open: None,
            composer_shown: false,
            composer_sent: false,
            clipboard: {
                let mut manager = clipboard::Manager::open(clipboard::data_dir(), saved.get("clipboardRetention").cloned().and_then(|r| serde_json::from_value(r).ok()).unwrap_or_default());
                if demo && std::env::var("EDE_SHELL_DEMO_CLIPBOARD").is_ok_and(|v| v == "1") {
                    let space = "space-1";
                    clipboard::demo_seed(&mut manager, space);
                }
                manager
            },
            widgets: placed.clone(),
            system_engine: None,
            system: Rc::new(RefCell::new(readings::System::new(asked_tx))),
            mailbox: mailbox::Mailbox::new(mailbox::service(cx)),
            picked_tx,
            weather_tx,
            _watcher: watcher,
            _apps_watcher: apps_watcher,
        }));
        // #EDE-92, #EDE-258: the arrows in the start menu (Cinnamon's columns).
        {
            let s = shell.clone();
            cx.intercept_keystrokes(move |event, window, cx| {
                // #EDE-273: Alt+Left in System Settings = its back button.
                let m = &event.keystroke.modifiers;
                let held = window.modifiers();
                if system_settings::is_back_key(&event.keystroke.key, m.alt || held.alt, m.control || m.shift || m.platform) {
                    let in_settings = s.borrow().surfaces.region(system_settings::DOCUMENT).is_some_and(|r| gpui::AnyWindowHandle::from(r.handle) == window.window_handle());
                    if in_settings {
                        let s = s.clone();
                        cx.defer(move |cx| settings_step(&s, uicore_model::settings::SettingsEvent::Back, false, cx));
                        cx.stop_propagation();
                        return;
                    }
                }
                // #EDE-315: the clipboard popup's keys.
                if clipboard_keystroke(&s, window.window_handle(), &event.keystroke.key, m.control, cx) {
                    cx.stop_propagation();
                    return;
                }
                let Some(step) = start_menu::key_of(&event.keystroke.key, event.keystroke.modifiers.modified()) else { return };
                if start_menu_step(&s, window.window_handle(), step, cx) {
                    cx.stop_propagation();
                }
            })
            .detach();
        }
        *shell_cell.borrow_mut() = Some(shell.clone());
        let opener = Rc::downgrade(&shell);
        holder_doc.borrow_mut().token = Some(Rc::new(move || start_menu_token(&opener.upgrade()?)));
        for doc in [holder_doc.clone(), shell.borrow().composer_doc.clone(), shell.borrow().wizard_doc.clone()] {
            say_no_chooser(&shell, &doc);
        }
        let for_escape = shell.clone();
        // The desktop's icons are the only files the shell lets out.
        gpui_linux::drag_files_as_icons();
        shell.borrow_mut().surfaces.set_escape(Rc::new(move |document, cx| designer::escape(&for_escape, document, cx)));
        clipboard_feed(&shell);
        history_refresh(&shell);
        overlays_refresh(&shell);
        exp_tray_refresh(&shell, cx);
        model_changed(&shell, cx);
        if !demo {
            // The outputs first: a stretched surface takes the output's size.
            outputs_refresh(&shell);
        } else {
            // #EDE-168: the output the taskbar's popups measure their room on.
            let outputs = with_ede(&shell, |ede| ede.outputs()).unwrap_or_default();
            let mut s = shell.borrow_mut();
            s.first_output = primary_of(&outputs).map(|o| (o.x, o.y, o.width, o.height));
            s.person_outputs = person_outputs(&outputs);
            // #EDE-256: the sample display at the output's real size, so the
            // layers fill a headless output of any size.
            let size = s.first_output.map(|o| (o.2, o.3));
            s.feed.set("/outputs", Value::Array(settings::demo_outputs(size)));
            sync_display_layout(&mut s);
        }
        // #EXP-2024: the spaces' feeds at the first display's size.
        spaces_feed(&shell);
        if demo {
            // The sample windows, before any document opens (the goldens).
            windows_changed(&shell, demo_windows(), vec![ede_protocol::WorkspaceInfo { index: 0, active: true, windows: vec![] }, ede_protocol::WorkspaceInfo { index: 1, active: false, windows: vec![] }], cx);
        } else {
            // The tray as it stands at start.
            tray_refresh(&shell);
        }

        // Every layer document on screen, the ground, the sidebar and the
        // taskbar first; popups wait for their anchor.
        let mut docs: Vec<Document> = ui.lock().unwrap_or_else(|p| p.into_inner()).documents().cloned().collect();
        docs.sort_by_key(layer_rank);
        for doc in &docs {
            if matches!(doc.surface, SurfaceHeader::Layer { on_demand: false, .. }) {
                open_layer(&shell, doc, cx);
            }
        }
        grounds::cover(&shell, cx);
        for change in initial {
            if let Change::Rejected { name, issues, .. } = change {
                tracing::warn!(document = %name, ?issues, "refused at start");
            }
        }
        // #EDE-202: a document the supervisor set aside at start (an older
        // release's, refused now), told once with the shell's own toast.
        for notice in ede_ui::take_notices(&dir) {
            let (title, body) = notice.toast();
            toast(&shell, &title, &body, cx);
        }
        if shell.borrow().surfaces.open_names().next().is_none() {
            tracing::warn!(dir = %dir.display(), "no layer document to draw (is the factory directory installed? arcos-ui --factory apps/ede/ui check)");
        }
        {
            // What the mail says outside its app. Not `toast`: that one logs.
            let of = Rc::downgrade(&shell);
            let say: mailbox::Say = Rc::new(move |_, words, cx| {
                if let Some(shell) = of.upgrade() {
                    notification_push(&shell, own_toast("Email".into(), words.into(), now_ms()), cx);
                }
            });
            shell.borrow().mailbox.borrow_mut().says(say);
        }
        // #VAPP-273: the apps on the Engine: booted, the placed widgets with them.
        shell.borrow_mut().engine_apps = engine_apps;
        widgets::computer_follow(&shell, true, cx);
        desktop_icons::feed(&shell);
        system_follow(&shell, cx);
        engine_boot(&shell, cx);
        let open_apps = shell.borrow().options.open_app.clone();
        for app in open_apps {
            launch_or_own(&shell, &app, cx);
        }

        // The main loop's inputs: file changes, window lists, hotkeys,
        // thumbnails, the bus, the services, the hosted popups, the clock.
        // #EXP-2555: each input wakes the loop when it sends; it no longer
        // looks every 100 ms whether one did.
        let (wake_tx, wake_rx) = flume::bounded::<()>(1);
        let changes_rx = woken(changes_rx, &wake_tx);
        let apps_rx = woken(apps_rx, &wake_tx);
        let windows_rx = woken(windows_rx, &wake_tx);
        let hotkeys_rx = woken(hotkeys_rx, &wake_tx);
        let menus_rx = woken(menus_rx, &wake_tx);
        let captures_rx = woken(captures_rx, &wake_tx);
        let locks_rx = woken(locks_rx, &wake_tx);
        let dbus_rx = woken(dbus_rx, &wake_tx);
        let voice_rx = woken(voice_rx, &wake_tx);
        let computer_rx = woken(computer_rx, &wake_tx);
        let mut computer_asked = false;
        let holder_feeds_rx = woken(holder_feeds_rx, &wake_tx);
        let chat_rx = woken(chat_rx, &wake_tx);
        let holder_doc_rx = woken(holder_doc_rx, &wake_tx);
        let holder_windows_rx = woken(holder_windows_rx, &wake_tx);
        let services_rx = woken(services_rx, &wake_tx);
        let outputs_rx = woken(outputs_rx, &wake_tx);
        let hosted_rx = woken(hosted_rx, &wake_tx);
        let team_deltas = woken_flume(team_deltas, &wake_tx);
        let urls_rx = woken(urls_rx, &wake_tx);
        let connect_open_rx = woken(connect_open_rx, &wake_tx);
        let signed_out_rx = woken(signed_out_rx, &wake_tx);
        let connect_rx = woken(connect_rx, &wake_tx);
        let account_changes = woken_flume(account_changes, &wake_tx);
        let share_rx = woken(share_rx, &wake_tx);
        let clipboard_rx = woken(clipboard_rx, &wake_tx);
        let samples_rx = woken(samples_rx, &wake_tx);
        let picked_rx = woken(picked_rx, &wake_tx);
        let weather_rx = woken(weather_rx, &wake_tx);
        let desktop_rx = woken(desktop_rx, &wake_tx);
        let _ = LOOP_WAKE.set(wake_tx);
        let s = shell.clone();
        cx.spawn(async move |cx| {
            let mut minute = clock::time();
            let (mut tray_pending, mut last_tray) = (false, Instant::now());
            let mut last_installs = Instant::now();
            let mut first_login = !demo && first_run::first_login(&config_dir, s.borrow().workspaces.session_account().is_some());
            loop {
                let mut dirty = false;
                while let Ok(changes) = changes_rx.try_recv() {
                    for change in changes {
                        cx.update(|cx| apply_change(&s, change, cx));
                    }
                }
                if apps_rx.try_iter().last().is_some() {
                    cx.update(|cx| apps_changed(&s, cx));
                }
                while let Ok((windows, workspaces)) = windows_rx.try_recv() {
                    cx.update(|cx| windows_changed(&s, windows, workspaces, cx));
                }
                while let Ok((name, at)) = hotkeys_rx.try_recv() {
                    cx.update(|cx| hotkey(&s, &name, at, cx));
                }
                while let Ok((kind, data)) = menus_rx.try_recv() {
                    cx.update(|cx| menu_event(&s, &kind, data, cx));
                }
                while let Ok(out) = captures_rx.try_recv() {
                    cx.update(|cx| capture_out(&s, out, cx));
                    dirty = true;
                }
                if let Some(locked) = locks_rx.try_iter().last() {
                    s.borrow_mut().locked = locked;
                    tracing::info!(locked, "session lock");
                }
                while let Ok(event) = dbus_rx.try_recv() {
                    cx.update(|cx| dbus_event(&s, event, cx));
                }
                if let Some(voice) = voice_rx.try_iter().last() {
                    s.borrow_mut().feed.set("/voice", voice);
                    dirty = true;
                }
                let asks = s.borrow().surfaces.is_open(device_applet::POPUP);
                if asks != computer_asked {
                    computer_asked = asks;
                    let _ = computer_watch.send(asks);
                }
                if let Some(rows) = computer_rx.try_iter().last() {
                    s.borrow_mut().feed.set("/computer", rows);
                    dirty = true;
                }
                if let Some(feeds) = holder_feeds_rx.try_iter().last() {
                    holder_feeds::keep(&mut s.borrow_mut().holder_feeds, feeds);
                    // #EDE-275: the Exponential modules follow the holder's account.
                    let signed_in = !s.borrow().holder_feeds.feeds["account"].is_null();
                    s.borrow_mut().settings_nav.set_holder(signed_in);
                    settings_feed(&s);
                    cx.update(|cx| model_changed(&s, cx));
                    dirty = true;
                }
                // #EDE-360: the Assistant chat's page from the holder.
                let chat_data: Vec<Value> = chat_rx.try_iter().collect();
                if !chat_data.is_empty() {
                    let moved = chat_data.into_iter().fold(false, |moved, data| s.borrow_mut().chat.accept(data) || moved);
                    if moved {
                        cx.update(|cx| chat_changed(&s, cx));
                    }
                }
                while let Ok((key, doc)) = holder_doc_rx.try_recv() {
                    cx.update(|cx| holder_doc_landed(&s, &key, doc, cx));
                    dirty = true;
                }
                if let Some(windows) = holder_windows_rx.try_iter().last() {
                    s.borrow_mut().holder_windows = windows;
                    cx.update(|cx| windows_regroup(&s, cx));
                    dirty = true;
                }
                while let Ok((domain, snapshot)) = services_rx.try_recv() {
                    let mut sh = s.borrow_mut();
                    // #EDE-316: a person-only domain never under `/services`.
                    if let Some(domain) = person_only::route(&domain) {
                        if domain == "mail" {
                            let mailbox = sh.mailbox.clone();
                            drop(sh);
                            cx.update(|cx| mailbox::snapshot(&mailbox, snapshot, cx));
                            continue;
                        }
                        let mut kept = sh.feed.get(person_only::ROOT).cloned().unwrap_or_else(|| json!({}));
                        kept[domain] = snapshot;
                        sh.feed.set(person_only::ROOT, kept);
                        dirty = true;
                        continue;
                    }
                    let mut services = sh.feed.get("/services").cloned().unwrap_or_else(|| json!({}));
                    if domain == "network" && snapshot["connected"] == true && services["network"]["connected"] != true {
                        sh.system.borrow_mut().network_back();
                    }
                    services[domain.as_str()] = settings::decorate(&domain, snapshot);
                    let applets = applets_json(&services);
                    sh.feed.set("/services", services);
                    sh.feed.set("/applets", applets);
                    dirty = true;
                }
                if outputs_rx.try_iter().count() > 0 {
                    cx.update(|cx| outputs_refresh_relayout(&s, cx));
                    // #EDE-369: the window's display (its scale) may have moved.
                    spaces_feed(&s);
                    dirty = true;
                }
                // The latest report per surface only (#EDE-65): a hover Popover
                // reports itself empty, then again once its data is in; the
                // window opens at the second size instead of the first.
                for (document, layers) in latest_reports(hosted_rx.try_iter()) {
                    // #EDE-252: a menu opening closes the hover previews (Cinnamon's
                    // right click hides the thumbnails); with the shell free (#EDE-75).
                    // They never get a window beside it: a second popup of
                    // the panel would end the menu.
                    let covered = previews_under_a_menu(&layers);
                    let mut layers = without_windowless_previews(&s.borrow().model, layers);
                    layers.retain(|l| !covered.contains(&l.owner));
                    cx.update(|cx| s.borrow_mut().surfaces.sync_hosted(&document, &layers, cx));
                    if !covered.is_empty() {
                        let region = s.borrow().surfaces.region(&document).cloned();
                        let hosted: Vec<_> = region.into_iter().flat_map(|r| covered.iter().map(move |owner| (r.clone(), owner.clone()))).collect();
                        cx.update(|cx| uicore_gpui::dismiss_hosted(hosted, cx));
                    }
                }
                // #EDE-56: a team store changed, a callback URL arrived, Connect reported.
                let mut teams_changed = false;
                let mut apps_changed = false;
                let mut tray_changed = false;
                while let Ok(delta) = team_deltas.try_recv() {
                    if let sync::ShapeDelta::Applied { shape, account_id, .. } = &delta {
                        if inbox::refreshes_tray(shape) {
                            tray_changed = true;
                        }
                        match *shape {
                            "teams" | "team_members" => teams_changed = true,
                            // #VAPP-273: the login's apps and records (#EXP-2782: every team's).
                            "apps" | "app_records" => {
                                if s.borrow().engine_on.as_deref() == Some(format!("login:{account_id}").as_str()) {
                                    apps_changed = true;
                                }
                            }
                            _ => {}
                        }
                    }
                }
                // A change of the teams follows below (`local_refresh`), apps and records with it.
                if apps_changed && !teams_changed {
                    cx.update(|cx| engine_follow(&s, cx));
                }
                while let Ok(url) = urls_rx.try_recv() {
                    // #EDE-226: the shell is this desktop's handler of
                    // exponential:// links: the sign-in's return is its own,
                    // every other link the app's.
                    let mine = s.borrow_mut().connect.callback(&url);
                    // #EDE-363: every other link through THE link router
                    // (#EDE-361's New and New issue included).
                    if !mine {
                        cx.update(|cx| link_open(&s, link_router::from_socket(&url), cx));
                    }
                }
                // #EDE-226: the app asks for the sign-in (its login is Connect).
                if connect_open_rx.try_iter().count() > 0 {
                    cx.update(|cx| connect_show(&s, cx));
                    dirty = true;
                }
                while let Ok((account_id, left)) = signed_out_rx.try_recv() {
                    if let Some((title, what_to_do)) = left {
                        cx.update(|cx| toast(&s, title, what_to_do, cx));
                    }
                    cx.update(|cx| account_changed(&s, api::AuthEvent::SignedOut { account_id }, cx));
                    teams_changed = true;
                    dirty = true;
                }
                if last_installs.elapsed() >= Duration::from_secs(1) {
                    last_installs = Instant::now();
                    cx.update(|cx| installs_follow(&s, cx));
                    // #EDE-293: the row's age moves with the clock, not only with the store.
                    if device_follow(&s) {
                        dirty = true;
                    }
                    let designing = designer::shown(&s);
                    cx.update(|cx| widgets::computer_follow(&s, designing, cx));
                }
                // #EDE-303: a new install's first login opens the first-run
                // wizard (its Connect step is the sign-in), once.
                if first_login && s.borrow().surfaces.is_open("taskbar") {
                    first_login = false;
                    tracing::info!("the first login: the first-run wizard");
                    cx.update(|cx| first_run_show(&s, cx));
                    dirty = true;
                }
                while let Ok(event) = connect_rx.try_recv() {
                    if matches!(event, connect::Event::Signed(_) | connect::Event::Failed(_)) {
                        cx.update(|cx| connect_reopen(&s, cx));
                    }
                    let signed = s.borrow_mut().connect.apply(event);
                    if let Some(account) = signed {
                        cx.update(|cx| account_changed(&s, api::AuthEvent::SignedIn { account_id: account.id }, cx));
                        teams_changed = true;
                    }
                    let feed = s.borrow().connect.feed();
                    s.borrow_mut().feed.set("/connecting", feed);
                    dirty = true;
                }
                // #EDE-223: a sign-in or sign-out in another process.
                while let Ok(event) = account_changes.try_recv() {
                    cx.update(|cx| account_changed(&s, event, cx));
                    teams_changed = true;
                    dirty = true;
                }
                while let Ok(event) = share_rx.try_recv() {
                    let done = s.borrow_mut().share.apply(event);
                    if let Some(shared) = done {
                        cx.update(|cx| share_done(&s, shared, cx));
                    }
                    cx.update(|cx| sharing_changed(&s, cx));
                }
                if teams_changed {
                    cx.update(|cx| local_refresh(&s, cx));
                }
                // #EDE-65: the tray's inbox and Needs you, at most once a second while a sync streams.
                tray_pending |= tray_changed;
                if tray_pending && last_tray.elapsed() >= Duration::from_secs(1) {
                    tray_pending = false;
                    last_tray = Instant::now();
                    cx.update(|cx| exp_tray_refresh(&s, cx));
                }
                let expired = s.borrow_mut().notifications.expire(Instant::now());
                if expired {
                    cx.update(|cx| notifications_changed(&s, cx));
                }
                let osd_over = s.borrow().osd_until.is_some_and(|t| Instant::now() >= t);
                if osd_over {
                    s.borrow_mut().osd_until = None;
                    cx.update(|cx| close(&s, "osd", cx));
                }
                let now = clock::time();
                if now != minute {
                    minute = now.clone();
                    // The inbox's and Needs you's ages.
                    tray_pending = true;
                    let mut sh = s.borrow_mut();
                    sh.feed.set("/time", json!(now));
                    sh.feed.set("/date", json!(clock::date()));
                    sh.feed.set("/dateText", clock::date_text());
                    dirty = true;
                }
                // #EDE-315: a desk's copy.
                let mut copied = false;
                while let Ok(read) = clipboard_rx.try_recv() {
                    if read.space == clipboard::PERSON {
                        s.borrow_mut().files_copied = desktop_files::transfer(&read.snapshot.items).is_some();
                    }
                    copied |= s.borrow_mut().clipboard.ingest(read);
                }
                if copied {
                    clipboard_feed(&s);
                    dirty = true;
                }
                // #EDE-314: the sampler's readings, a picked colour, a forecast.
                if let Some(snap) = samples_rx.try_iter().last() {
                    let system = s.borrow().system.clone();
                    system.borrow_mut().sampled(snap);
                }
                while let Ok(picked) = picked_rx.try_recv() {
                    cx.update(|cx| widgets::picked(&s, picked, cx));
                }
                while let Ok(fetched) = weather_rx.try_recv() {
                    let system = s.borrow().system.clone();
                    system.borrow_mut().weather_done(fetched, now_ms().max(0) as u64);
                }
                widgets::tick(&s);
                // #AOS-26: the desktop's icons follow the display, the widgets, the drives and the folder.
                cx.update(|cx| desktop_icons::follow(&s, cx));
                if desktop_rx.try_iter().count() > 0 {
                    cx.update(|cx| desktop_icons::rescan(&s, cx));
                }
                // #EXP-2024: the capture targets follow what is open (a hosted
                // list, a layer, the lock); the loop wakes only when they moved.
                thumbnails_retarget(&s);
                let due = s.borrow().buttons_due;
                if due > 0 {
                    // One not drawn yet is looked for again a few beats long.
                    let all = cx.update(|cx| tell_window_buttons(&s, cx));
                    s.borrow_mut().buttons_due = if all { 0 } else { due - 1 };
                }
                if dirty {
                    cx.update(|cx| refresh(&s, cx));
                }
                cx.update(|cx| fit_popups(&s, cx));
                // #EXP-2555: what is time-driven keeps the 100 ms beat while it
                // runs (a toast's or the OSD's end, the tray's once-a-second
                // refresh, a taskbar popup fitting its content, the first
                // login's Connect); otherwise the loop sleeps until an input
                // wakes it, the next minute, or the installs' 1 s look.
                let beat = {
                    let sh = s.borrow();
                    sh.notifications.any_toast() || sh.osd_until.is_some() || tray_pending || first_login || sh.buttons_due > 0 || !sh.popup_rooms.is_empty()
                };
                let wait = if beat {
                    Duration::from_millis(100)
                } else {
                    let to_minute = Duration::from_millis(60_000 - (now_ms().rem_euclid(60_000)) as u64);
                    to_minute.min(Duration::from_secs(1).saturating_sub(last_installs.elapsed()).max(Duration::from_millis(10)))
                };
                let timer = cx.background_executor().timer(wait);
                let _ = futures_util::future::select(std::pin::pin!(wake_rx.recv_async()), std::pin::pin!(timer)).await;
                while wake_rx.try_recv().is_ok() {}
            }
        })
        .detach();

        let open_now = shell.borrow().options.open.clone();
        for name in open_now {
            // The goldens: the switcher opens as Alt+Tab would (the sample windows, the second selected).
            if name == "switcher" {
                switcher_step(&shell, ShellEvent::AltTabNext, cx);
                switcher_show(&shell, cx);
            } else if name == system_settings::DOCUMENT {
                settings_show(&shell, cx);
            } else if name == assistant_chat::DOCUMENT {
                assistant_open(&shell, cx);
            } else if name == composer::DOCUMENT {
                composer_show(&shell, None, cx);
            } else if name == first_run::DOCUMENT {
                first_run_show(&shell, cx);
            } else if pages::base_document(&name).is_some() {
                // #EDE-363: the goldens' issue and board windows (`--open issue:<id>`).
                page_show(&shell, &name, cx);
            } else if name == spaces::VIEW {
                // The goldens: the demo's window (EDE_SHELL_DEMO_SPACES=window|full).
                if !shell.borrow().spaces.window_wanted() {
                    shell.borrow_mut().spaces.open(None);
                }
                spaces_changed(&shell, cx);
            } else {
                open_on_demand(&shell, &name, cx);
            }
        }
        if demo {
            designer::demo(&shell, cx);
        }
        let wanted_popups = shell.borrow().options.popup.clone();
        if !wanted_popups.is_empty() {
            let s = shell.clone();
            cx.spawn(async move |cx| {
                cx.background_executor().timer(Duration::from_millis(700)).await;
                let all = wanted_popups.iter().any(|p| p == "all");
                let names: Vec<String> = s.borrow().ui.lock().unwrap_or_else(|p| p.into_inner()).documents().filter(|d| matches!(d.surface, SurfaceHeader::Popup { .. }) && (all || wanted_popups.contains(&d.name))).map(|d| d.name.clone()).collect();
                cx.update(|cx| {
                    for name in names {
                        if name == "start-menu" || name == "menu" {
                            start_menu_toggle(&s, cx);
                        } else if name == widgets::DETAIL {
                            // The first dock widget's details, at its button.
                            widgets::details_first(&s, cx);
                        } else {
                            toggle_popup(&s, &name, cx);
                        }
                    }
                });
            })
            .detach();
        }
        let exit_after = shell.borrow().options.exit_after;
        if let Some(ms) = exit_after {
            cx.spawn(async move |cx| {
                cx.background_executor().timer(Duration::from_millis(ms)).await;
                cx.update(|cx| cx.quit());
            })
            .detach();
        }
    });
}

#[cfg(test)]
mod survey_ede305 {
    use super::*;

    /// #EDE-297: the status icons' tooltips say what they show.
    #[test]
    fn the_status_icons_tooltips_name_their_state() {
        let tips = |services: Value| {
            let a = applets_json(&services);
            (a["network"]["tooltip"].as_str().unwrap_or_default().to_string(), a["sound"]["tooltip"].as_str().unwrap_or_default().to_string())
        };
        let (net, sound) = tips(json!({"network": {"available": true, "connected": true, "wiredConnected": true}, "sound": {"available": true, "volume": 40, "muted": false}}));
        assert_eq!((net.as_str(), sound.as_str()), ("Wired, connected", "Volume 40 %"));
        let (net, sound) = tips(json!({"network": {"available": true, "connected": true, "wifiEnabled": true, "accessPoints": [{"ssid": "Home", "active": true}]}, "sound": {"available": true, "volume": 40, "muted": true}}));
        assert_eq!((net.as_str(), sound.as_str()), ("Wi-Fi, connected to Home", "Volume muted"));
        let (net, sound) = tips(json!({"network": {"available": false}, "sound": {"available": false, "reason": "no PipeWire"}}));
        assert_eq!((net.as_str(), sound.as_str()), ("Network unavailable", "No output devices"), "no data: no bare %");
        let battery = applets_json(&json!({"power": {"battery": {"present": true, "percent": 73}, "batteryText": "73% · 2:10 left"}}));
        assert_eq!(battery["battery"]["tooltip"], "Battery 73% · 2:10 left");
    }

    /// #EDE-305: the shell's own windows wear their concept icon on the taskbar.
    #[test]
    fn the_shells_windows_have_their_concept_icon() {
        assert_eq!(shell_window_concept(system_settings::APP_ID), Some("nav-settings"));
        assert_eq!(shell_window_concept(&format!("{}.desktop", system_settings::APP_ID)), Some("nav-settings"));
        assert_eq!(shell_window_concept(connect::APP_ID), Some("brand-exponential"));
        assert_eq!(shell_window_concept("firefox"), None);
        let connect = uicore_docs::doc(connect::DOCUMENT).expect("connect").json();
        assert_eq!(connect["surface"]["window"]["appId"], connect::APP_ID, "the dialog's app id is the one the shell maps");
    }
}

#[cfg(test)]
mod notification_lifetime {
    use super::*;

    fn toast(id: u32) -> dbus::Notification {
        dbus::Notification { id, expires_at: Some(Instant::now()), ..failed_toast("send", "message", "", 0) }
    }

    /// #EDE-135: the toast leaves, the row stays in the bell with its
    /// actions, so its id stays alive (no NotificationClosed yet).
    #[test]
    fn a_toast_that_expires_keeps_its_notification_while_the_bell_lists_it() {
        let mut n = Notifications::default();
        n.push(toast(7));
        assert!(n.expire(Instant::now() + Duration::from_secs(1)), "the toast left");
        assert!(n.toasts.is_empty());
        assert!(n.list.iter().any(|x| x.id == 7), "the bell keeps the row");
        // The id stays alive: a press on the row later still reaches the app.
        assert!(n.remove(7), "the row's dismiss is what closes it");
    }

    /// The 101st notification pushes the oldest row out: that one closes.
    #[test]
    fn the_hundred_row_cut_closes_what_it_removes() {
        let mut n = Notifications::default();
        for id in 1..=100 {
            assert!(n.push(toast(id)).is_empty());
        }
        assert_eq!(n.push(toast(101)), vec![1]);
        assert_eq!(n.list.len(), 100);
        assert!(!n.toasts.contains(&1));
    }
}

/// #EDE-196: a toast's presses reach the app that sent it, end to end: a
/// fake app on a private bus calls `Notify`, the shell's notification
/// server hears it, the toast document as it ships draws it from the feed,
/// a press resolves through the document's own bindings, and the app hears
/// the spec's signals. The release check's snapd question sent
/// `{"key":"yes"}` alone, so no app ever heard a press.
#[cfg(test)]
mod toast_presses {
    use super::*;
    use eui_core::surface::{OutEvent, Surface};

    /// An app on the bus: it sends notifications and hears the server's signals.
    struct FakeApp {
        conn: zbus::blocking::Connection,
        signals: mpsc::Receiver<(String, Value)>,
    }

    impl FakeApp {
        fn connect(bus: &dbus::private_bus::PrivateBus) -> FakeApp {
            let conn = bus.builder().and_then(|b| b.build()).expect("the app's connection");
            let rule = zbus::MatchRule::builder().msg_type(zbus::message::Type::Signal).interface(dbus::NOTIFICATIONS_NAME).expect("the interface").build();
            let iter = zbus::blocking::MessageIterator::for_match_rule(rule, &conn, None).expect("the app listens");
            let (tx, signals) = mpsc::channel();
            std::thread::spawn(move || {
                for msg in iter.flatten() {
                    let member = msg.header().member().map(|m| m.to_string()).unwrap_or_default();
                    let body = match member.as_str() {
                        "ActionInvoked" => msg.body().deserialize::<(u32, String)>().map(|(id, key)| json!([id, key])),
                        "NotificationClosed" => msg.body().deserialize::<(u32, u32)>().map(|(id, reason)| json!([id, reason])),
                        _ => continue,
                    };
                    if tx.send((member, body.expect("the spec's signature"))).is_err() {
                        break;
                    }
                }
            });
            FakeApp { conn, signals }
        }

        /// `Notify` as libnotify sends it; the server's id.
        fn notify(&self, summary: &str, actions: &[&str], resident: bool) -> u32 {
            let mut hints: HashMap<&str, zbus::zvariant::Value> = HashMap::new();
            if resident {
                hints.insert("resident", zbus::zvariant::Value::from(true));
            }
            let reply = self
                .conn
                .call_method(Some(dbus::NOTIFICATIONS_NAME), dbus::NOTIFICATIONS_PATH, Some(dbus::NOTIFICATIONS_NAME), "Notify", &("fake-app", 0u32, "", summary, "", actions.to_vec(), hints, 0i32))
                .expect("Notify answers");
            reply.body().deserialize::<u32>().expect("an id")
        }

        /// The next signal the app hears, within a few seconds.
        fn heard(&self) -> Option<(String, Value)> {
            self.signals.recv_timeout(Duration::from_secs(5)).ok()
        }

        /// Nothing more within a moment.
        fn quiet(&self) -> bool {
            self.signals.recv_timeout(Duration::from_millis(300)).is_err()
        }
    }

    /// The server's next notification, into the shell's list.
    fn arrived(rx: &mpsc::Receiver<dbus::Event>, n: &mut Notifications) {
        loop {
            match rx.recv_timeout(Duration::from_secs(5)).expect("the server heard it") {
                dbus::Event::Notified(notification) => {
                    n.push(notification);
                    return;
                }
                _ => continue,
            }
        }
    }

    /// The toast document as it ships, drawn from the shell's feed.
    fn toasts(n: &Notifications) -> Surface {
        let source = uicore_docs::doc("notifications").expect("the toast document").json();
        let doc = ede_ui::validate_document("notifications", &source).expect("it validates as shipped");
        let mut s = doc.surface(uicore_docs::factory_theme());
        s.set_data("/notifications", Some(n.to_json())).expect("the feed binds");
        s.set_viewport(380.0, 0.0, None);
        s.layout(&mut eui_core::measure::FixedMeasure::default());
        s
    }

    /// The live nodes `pick` matches.
    fn find(s: &mut Surface, pick: impl Fn(&eui_core::surface::PlacedNode) -> bool) -> Vec<eui_core::surface::PlacedNode> {
        s.nodes().into_iter().filter(|n| !n.removed && pick(n)).collect()
    }

    /// An action button of a toast (the template `toast_action`'s items).
    fn is_action(n: &eui_core::surface::PlacedNode) -> bool {
        n.component == "Button" && n.part.is_none() && n.id.starts_with("toast_action.")
    }

    /// The labels of the toasts' action buttons, sorted.
    fn button_labels(s: &mut Surface) -> Vec<String> {
        let mut labels: Vec<String> = find(s, is_action).iter().filter_map(|n| n.props.get("label").and_then(Value::as_str).map(String::from)).collect();
        labels.sort();
        labels
    }

    /// The host function a press on node `index` calls, with its resolved args.
    fn press(s: &mut Surface, index: u32) -> (String, Value) {
        s.event(index, "press", None)
            .into_iter()
            .find_map(|e| match e {
                OutEvent::FunctionCall { name, args, .. } => Some((name, args)),
                _ => None,
            })
            .expect("the press calls a host function")
    }

    fn press_button(s: &mut Surface, label: &str) -> (String, Value) {
        let button = find(s, |n| is_action(n) && n.props.get("label").and_then(Value::as_str) == Some(label));
        assert_eq!(button.len(), 1, "one {label} button");
        press(s, button[0].index)
    }

    /// The press on the card itself (not on one of its buttons).
    fn press_card(s: &mut Surface) -> (String, Value) {
        let cards = find(s, |n| n.component == "Box" && n.pressable && n.id.starts_with("toast."));
        assert_eq!(cards.len(), 1, "one toast card is a press target");
        press(s, cards[0].index)
    }

    /// What the shell's host function does with the press (`ede_notify_open`
    /// = the card itself, `ede_notify_action` = a button).
    fn dispatch(n: &mut Notifications, server: &dbus::Dbus, (name, args): (String, Value)) -> bool {
        let id = args["id"].as_u64().expect("the press names its notification") as u32;
        match name.as_str() {
            "ede_notify_open" => n.invoke(Some(server), id, None),
            "ede_notify_action" => n.invoke(Some(server), id, Some(args["key"].as_str().expect("and its action"))),
            other => panic!("the toast called {other}"),
        }
    }

    #[test]
    fn an_action_button_reaches_the_app_with_the_toast_s_id_and_its_key() {
        let bus = dbus::private_bus::PrivateBus::start();
        let (tx, rx) = mpsc::channel();
        let server = dbus::Dbus::start_on(bus.builder(), tx, || "12:00".into()).expect("the shell on the private bus");
        let app = FakeApp::connect(&bus);
        let mut n = Notifications::default();

        // snapd-desktop-integration's question: Yes, No and the default action.
        let id = app.notify("Some required themes are missing.", &["yes", "Yes", "no", "No", "default", "default"], false);
        arrived(&rx, &mut n);
        let mut s = toasts(&n);
        assert_eq!(button_labels(&mut s), ["No", "Yes"], "the default action is no button");
        let call = press_button(&mut s, "Yes");
        assert_eq!(call, ("ede_notify_action".to_string(), json!({"id": id, "key": "yes"})), "the press names the toast and the action");
        assert!(dispatch(&mut n, &server, call));
        assert_eq!(app.heard(), Some(("ActionInvoked".into(), json!([id, "yes"]))));
        assert_eq!(app.heard(), Some(("NotificationClosed".into(), json!([id, 2]))), "then it closes, dismissed");
        assert!(app.quiet());
        assert!(n.list.is_empty() && n.toasts.is_empty());

        // The card itself is the default action.
        let id = app.notify("Release notes", &["default", "Open", "archive", "Archive"], false);
        arrived(&rx, &mut n);
        let mut s = toasts(&n);
        assert_eq!(button_labels(&mut s), ["Archive"], "Open is the card itself");
        let call = press_card(&mut s);
        assert_eq!(call, ("ede_notify_open".to_string(), json!({"id": id})));
        assert!(dispatch(&mut n, &server, call));
        assert_eq!(app.heard(), Some(("ActionInvoked".into(), json!([id, "default"]))));
        assert_eq!(app.heard(), Some(("NotificationClosed".into(), json!([id, 2]))));
        assert!(app.quiet());

        // Without a default action the card's press only dismisses it.
        let id = app.notify("Updates installed", &[], false);
        arrived(&rx, &mut n);
        let mut s = toasts(&n);
        assert!(dispatch(&mut n, &server, press_card(&mut s)));
        assert_eq!(app.heard(), Some(("NotificationClosed".into(), json!([id, 2]))), "no ActionInvoked the app never offered");
        assert!(app.quiet());

        // A resident notification stays (the bell keeps it); its toast goes.
        let id = app.notify("Call", &["answer", "Answer"], true);
        arrived(&rx, &mut n);
        let mut s = toasts(&n);
        assert!(dispatch(&mut n, &server, press_button(&mut s, "Answer")));
        assert_eq!(app.heard(), Some(("ActionInvoked".into(), json!([id, "answer"]))));
        assert!(app.quiet(), "a resident notification does not close");
        assert!(n.list.iter().any(|x| x.id == id) && !n.toasts.contains(&id));
        // An action it never offered reaches nothing.
        assert!(!n.invoke(Some(&server), id, Some("hang-up")));
        assert!(app.quiet());
    }
}

/// #ERR-29: both binaries of this crate report like the compositor (the
/// same check as ede-session's packaging test, which CI runs only when eDE
/// itself changes).
#[cfg(test)]
mod diagnostics {
    /// `lead` = the statements `main` starts with: the crash monitor's
    /// dispatch first.
    fn starts_diagnostics(bin: &str, source: &str, lead: &[&str], components: &[&str]) {
        // The body of `main` alone (this test's own text is in the file too).
        let main = &source[source.find("\nfn main(").expect("a main") + 1..];
        let main = &main[..main.find("\n}\n").expect("the end of main")];
        let first: Vec<&str> = main.lines().skip(1).map(str::trim).filter(|l| !l.is_empty() && !l.starts_with("//")).take(lead.len()).collect();
        assert_eq!(first, lead, "{bin}: the crash monitor's dispatch comes first");
        assert_eq!(main.matches("run_crash_monitor_if_requested").count(), 1, "{bin}: one dispatch");
        assert!(main.contains("ede_observability::init_with(") && main.contains("ede_observability::watch_native_crashes("), "{bin} starts diagnostics");
        // #AOS-62: before the diagnostics make the cache's directory.
        assert!(main.find("ede_dirs::link_at_start();").is_some_and(|link| link < main.find("ede_observability::init_with(").unwrap()), "{bin} links the person's directories first");
        assert!(main.contains("ede_observability::Output::Stderr, ede_observability::Trail::Places)"), "{bin}: stdout is a protocol, and no line's text leaves the machine");
        assert!(!source.contains(&["tracing_subscriber", "::fmt()"].concat()), "{bin}: a second subscriber panics");
        for component in components {
            assert!(source.contains(&format!("\"{component}\"")), "{bin}: tagged {component}");
        }
    }

    #[test]
    fn the_shell_and_the_sealed_surfaces_start_diagnostics() {
        starts_diagnostics("arcos-shell", include_str!("main.rs"), &["ede_observability::run_crash_monitor_if_requested();"], &["shell"]);
        // #EDE-316 (S8), #EDE-322: the dispatch first, as in the shell (it
        // runs only when its own argument comes first, never for a secret
        // prompt's `secret`), and the password prompts (secret, lock,
        // polkit) never start the reporting diagnostics.
        let sealed = include_str!("bin/ede-sealed/main.rs");
        starts_diagnostics(
            "arcos-sealed",
            sealed,
            &["ede_observability::run_crash_monitor_if_requested();"],
            &["sealed-lock", "sealed-polkit", "sealed-consent", "sealed-share"],
        );
        let reporting = sealed.find("ede_observability::init_with(").expect("consent and share report");
        let gate = sealed.find("let _diagnostics = if matches!(mode, \"secret\" | \"lock\" | \"polkit\") {").expect("the password prompts' gate");
        let quiet = sealed[gate..reporting].trim_start_matches(|c| c != '{');
        assert!(gate < reporting && quiet.contains("secret::init_log();") && quiet.contains("None") && quiet.contains("} else {"), "exponential-sealed: secret, lock and polkit log locally and report nothing");
    }

    /// #ERR-32: a release build of both binaries keeps the `log` lines of
    /// the libraries they link (api, sync, elocal, emcp, eengine-desktop,
    /// gpui, crash-monitor) at least from WARN. Cargo unifies features, so
    /// one crate turning on a `log` level feature compiles the lines out of
    /// every binary in its graph: the runner's `release_max_level_off` did.
    /// The features `cargo tree` resolves for this package alone, the way
    /// `apps/ede/packaging/stage.sh` builds it (`-p ede-shell --bins`).
    #[test]
    fn a_release_build_keeps_the_log_lines() {
        let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
        let manifest = concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml");
        let out = std::process::Command::new(cargo)
            .args(["tree", "--locked", "--offline", "--manifest-path", manifest, "-p", "ede-shell", "-e", "features,no-dev", "-i", "log", "--depth", "1", "--prefix", "none"])
            .output()
            .expect("cargo runs");
        let tree = String::from_utf8_lossy(&out.stdout);
        assert!(out.status.success() && tree.lines().any(|line| line.starts_with("log v")), "cargo tree: {}{tree}", String::from_utf8_lossy(&out.stderr));
        // `log`'s STATIC_MAX_LEVEL in a release build: the strictest
        // `release_max_level_*`, else the strictest `max_level_*`, else trace.
        const LEVELS: [&str; 6] = ["off", "error", "warn", "info", "debug", "trace"];
        let strictest = |prefix: &str| LEVELS.iter().position(|level| tree.contains(&format!("log feature \"{prefix}{level}\"")));
        let kept = strictest("release_max_level_").or_else(|| strictest("max_level_")).unwrap_or(LEVELS.len() - 1);
        assert!(kept >= 2, "a release build compiles `log` down to `{}`:\n{tree}", LEVELS[kept]);
    }
}

#[cfg(test)]
mod function_names {
    /// Every host function a factory document's header allows is one this
    /// shell matches by that exact (flat, A2UI 1.0) name; `set` is genUI's
    /// own. #VAPP-289 renamed the documents' calls to `ede_*` while the
    /// headers and the shell said `ede.*`, so eDE 0.2.5 drew only the ground.
    #[test]
    fn the_factory_documents_name_functions_the_shell_matches() {
        let source = include_str!("main.rs");
        let mut checked = 0;
        for doc in uicore_docs::DOCS {
            let parsed: serde_json::Value = doc.json();
            for f in parsed["surface"]["functions"].as_array().into_iter().flatten().filter_map(serde_json::Value::as_str) {
                if f == "set" {
                    continue;
                }
                assert!(f.starts_with("ede_"), "{}: {f} is not an ede_* host function", doc.name);
                assert!(source.contains(&format!("\"{f}\"")), "{}: the shell never matches {f}", doc.name);
                checked += 1;
            }
        }
        assert!(checked > 40, "the headers were read ({checked})");
    }

    /// #EDE-93: a press opens the popups whose anchor is the pressed
    /// component's id (`popups_of`), so every factory popup's anchor names a
    /// component of its parent document. #VAPP-289 renamed the taskbar's
    /// `applet-sound` to `applet_sound` while the popup kept the old anchor,
    /// so a click on the sound applet opened nothing.
    #[test]
    fn every_factory_popup_anchors_at_a_component_of_its_parent() {
        fn ids(node: &serde_json::Value, out: &mut Vec<String>) {
            match node {
                serde_json::Value::Object(map) => {
                    if let Some(id) = map.get("id").and_then(serde_json::Value::as_str) {
                        out.push(id.to_string());
                    }
                    map.values().for_each(|v| ids(v, out));
                }
                serde_json::Value::Array(items) => items.iter().for_each(|v| ids(v, out)),
                _ => {}
            }
        }
        let docs: Vec<(&str, serde_json::Value)> = uicore_docs::DOCS.iter().map(|d| (d.name, d.json())).collect();
        let mut checked = Vec::new();
        for (name, doc) in &docs {
            let popup = &doc["surface"]["popup"];
            let (Some(parent), Some(anchor)) = (popup["parent"].as_str(), popup["anchor"].as_str()) else { continue };
            let (_, parent_doc) = docs.iter().find(|(n, _)| *n == parent).unwrap_or_else(|| panic!("{name}: no parent document {parent}"));
            let mut parent_ids = Vec::new();
            ids(&parent_doc["root"], &mut parent_ids);
            assert!(parent_ids.iter().any(|id| id == anchor), "{name}: {parent} has no component {anchor}");
            checked.push(*name);
        }
        assert!(checked.contains(&"applet-sound"), "the sound applet is a popup ({checked:?})");
    }
}

#[cfg(test)]
mod switcher {
    use super::*;

    fn opened(windows: &[(&str, &str, &str, usize, bool)]) -> ShellState {
        let mut s = ShellState::default();
        s.workspaces.count = 2;
        for (id, app, title, workspace, _) in windows {
            s = reduce(&s, &ShellEvent::WindowOpened { id: id.to_string(), app: app.to_string(), title: title.to_string(), workspace: *workspace });
        }
        for (id, ..) in windows.iter().rev() {
            s = reduce(&s, &ShellEvent::WindowFocused { id: id.to_string() });
        }
        for (id, .., minimized) in windows {
            if *minimized {
                s = reduce(&s, &ShellEvent::WindowMinimized { id: id.to_string() });
            }
        }
        s
    }

    /// #EDE-65: the current workspace's windows (minimized included) with
    /// their app icons, the second most recent selected, its title under the tiles.
    #[test]
    fn the_feed_lists_this_workspaces_windows_with_icons_and_the_selected_title() {
        let s = opened(&[("w1", "firefox", "Firefox", 0, false), ("w2", "nemo", "Files", 0, true), ("w3", "code", "Elsewhere", 1, false)]);
        let s = reduce(&s, &ShellEvent::AltTabNext);
        let feed = switcher_feed(&s, 9, |app| format!("icon:{app}"), |app| super::shell_window_concept(app).map(String::from), |id| format!("thumb:{id}"));
        assert_eq!(feed["title"], "Files");
        let windows = feed["windows"].as_array().unwrap();
        assert_eq!(windows.len(), 2);
        assert_eq!(windows[1], json!({"id": "w2", "title": "Files", "app": "nemo", "icon": "icon:nemo", "builtin": false, "concept": "nav-apps", "minimized": true, "selected": true, "thumbnail": "thumb:w2"}));
        assert_eq!(windows[0]["selected"], false);
    }

    #[test]
    fn alt_grave_lists_only_the_focused_apps_windows() {
        let s = opened(&[("w1", "firefox", "One", 0, false), ("w2", "nemo", "Files", 0, false), ("w3", "firefox", "Two", 0, false)]);
        let s = reduce(&s, &ShellEvent::AltTabNextApp);
        let feed = switcher_feed(&s, 9, |_| String::new(), |app| super::shell_window_concept(app).map(String::from), |_| String::new());
        let ids: Vec<&str> = feed["windows"].as_array().unwrap().iter().filter_map(|w| w["id"].as_str()).collect();
        assert_eq!(ids, ["w1", "w3"]);
        assert_eq!(feed["title"], "Two");
    }

    /// #EDE-65: Mint's hover: the pointer entering a tile selects it, the
    /// title under the tiles follows; the selected tile, a window not listed
    /// or a closed switcher change nothing.
    #[test]
    fn a_hovered_tile_becomes_the_selection() {
        let s = opened(&[("w1", "firefox", "Firefox", 0, false), ("w2", "nemo", "Files", 0, false), ("w3", "code", "Code", 0, false), ("w4", "code", "Elsewhere", 1, false)]);
        assert_eq!(alt_tab_hover(&s, "w3"), None, "closed");
        let s = reduce(&s, &ShellEvent::AltTabNext);
        assert_eq!(s.alt_tab.selected, 1);
        let event = alt_tab_hover(&s, "w3").expect("w3 is the third tile");
        assert_eq!(event, ShellEvent::AltTabSelect { index: 2 });
        let s = reduce(&s, &event);
        let feed = switcher_feed(&s, 9, |_| String::new(), |app| super::shell_window_concept(app).map(String::from), |_| String::new());
        let selected: Vec<bool> = feed["windows"].as_array().unwrap().iter().map(|w| w["selected"] == true).collect();
        assert_eq!(selected, [false, false, true]);
        assert_eq!(feed["title"], "Code");
        assert_eq!(alt_tab_hover(&s, "w3"), None, "already selected");
        assert_eq!(alt_tab_hover(&s, "w4"), None, "another workspace");
        assert_eq!(alt_tab_hover(&s, "w9"), None, "unknown");
    }

    /// The factory switcher's tile calls it with its window on `on.hover`.
    #[test]
    fn the_switcher_tile_selects_on_hover() {
        let doc = uicore_docs::DOCS.iter().find(|d| d.name == "switcher").expect("the switcher document");
        let parsed: Value = doc.json();
        let tile = parsed["root"]["children"].as_array().unwrap().iter().find(|c| c["id"] == "tile").expect("the tile");
        assert_eq!(tile["on"]["hover"], json!({"functionCall": {"@call": "ede_alt_tab_select", "args": {"window": {"@path": "id"}}}}));
    }

    #[test]
    fn the_popup_hugs_its_tiles_and_stays_on_the_output() {
        assert_eq!(switcher_width(3, 1920), 2 * 21 + 3 * 168 + 2 * 10);
        assert_eq!(switcher_width(0, 1920), switcher_width(1, 1920));
        assert_eq!(switcher_width(40, 1280), switcher_width(6, 1280), "six whole tiles, none cut off");
        assert!(switcher_width(40, 1280) <= 1280 - 20);
    }

    /// #AOS-28: with more windows than fit, the selected one is always shown.
    #[test]
    fn the_selection_is_on_the_page_shown() {
        for (n, fits) in [(3, 6), (6, 6), (7, 6), (20, 6), (5, 1)] {
            for selected in 0..n {
                let first = switcher_page(n, selected, fits);
                assert!((first..first + fits).contains(&selected) && first + fits.min(n) <= n, "{selected} of {n}, {fits} fit: from {first}");
            }
        }
    }

    #[test]
    fn the_overviews_fit_their_output() {
        assert_eq!((expo_size(4, (2560, 1440)), expo_tile(4, 844)), ((1200, 844), 365));
        assert_eq!(expo_size(4, (1920, 1080)), (1200, 844));
        // A small screen and nine workspaces: smaller tiles, all of them.
        for (n, out) in [(4, (1280, 800)), (9, (1920, 1080)), (4, (854, 534))] {
            let (width, height) = expo_size(n, out);
            assert!(width <= out.0 - 32 && height <= out.1 - 72, "{out:?}: {width}×{height}");
            let rows = n.div_ceil(2) as u32;
            assert!(EXPO_HEAD + rows * (expo_tile(n, height) + EXPO_GAP) <= height, "{n} on {out:?}");
        }
        assert_eq!(scale_size(1, (1920, 1080)), (480, 320));
        assert_eq!(scale_size(4, (1920, 1080)), (1274, 320));
        assert_eq!(scale_size(6, (1920, 1080)), (962, 510));
        assert_eq!(scale_size(40, (1920, 1080)), (1274, 1008));
        assert_eq!(scale_size(3, (854, 534)).0, 650);
    }

    #[test]
    fn titles_that_start_alike_are_told_apart() {
        let of = |titles: &[&str]| told_apart(titles, 30);
        assert_eq!(of(&["Summer exhibition floor plan revision 1.txt", "Summer exhibition floor plan revision 2.txt", "Notes"]), ["Summer … revision 1.txt", "Summer … revision 2.txt", "Notes"]);
        // A short start stays, and so do two of the same name.
        assert_eq!(of(&["Home", "Home folder"]), ["Home", "Home folder"]);
        assert_eq!(of(&["The very same long window title", "The very same long window title"]), ["The very same long window title", "The very same long window title"]);
        assert_eq!(of(&["Überlänge im Titel für alle Fenster eins", "Überlänge im Titel für alle Fenster zwei"]), ["Überlänge … Fenster eins", "Überlänge … Fenster zwei"]);
        assert!(of(&[]).is_empty());
    }

    /// #EDE-225: the switcher opens on the output with most of the focused
    /// window, as the compositor places it, and is sized to that one.
    #[test]
    fn the_switcher_is_sized_to_the_focused_windows_output() {
        let outputs = [(0, 0, 1920, 1080), (1920, 0, 1280, 800)];
        let window = |x: i32, width: i32| ede_protocol::WindowInfo { id: ede_protocol::WindowId::new("w").unwrap(), title: None, app_id: None, x, y: 100, width, height: 600, focused: true, fullscreen: false, protected: false, x11: false, workspace: 0, minimized: false, maximized: false, sticky: false, urgent: false, space: None };
        assert_eq!(output_of(&outputs, &window(100, 800)), Some(outputs[0]));
        assert_eq!(output_of(&outputs, &window(1920, 1280)), Some(outputs[1]));
        // Across the edge: where most of it is.
        assert_eq!(output_of(&outputs, &window(1800, 800)), Some(outputs[1]));
        assert_eq!(output_of(&outputs, &window(-5000, 800)), None);
        // The shell's overlays are named as the compositor lets them above a fullscreen window.
        for name in ["switcher", "expo", "scale", "osd"] {
            assert!(ede_protocol::ABOVE_FULLSCREEN_NAMESPACES.contains(&uicore_gpui::layer_namespace(&uicore_gpui::LayerShellHost::default().namespace, name).as_str()), "{name}");
        }
    }
}

#[cfg(test)]
mod hosted_reports {
    use super::*;

    /// #EDE-65: the taskbar's hover previews report themselves empty (50 px)
    /// and again with their windows in one tick; the popup opens once, at
    /// the second size.
    #[test]
    fn only_each_surfaces_last_report_counts() {
        let layer = |owner: &str| serde_json::from_value::<Layer>(json!({"layer": 1, "kind": "popover", "owner": owner, "root": 0, "position": "anchored", "class": "overlay", "frames": []})).unwrap();
        let reports = vec![("taskbar".to_string(), vec![layer("empty")]), ("sidebar".to_string(), vec![]), ("taskbar".to_string(), vec![layer("filled")])];
        let latest = latest_reports(reports);
        assert_eq!(latest.len(), 2);
        assert_eq!(latest[0].0, "sidebar");
        assert_eq!((latest[1].0.as_str(), latest[1].1[0].owner.as_str()), ("taskbar", "filled"));
    }
}

#[cfg(test)]
mod layer_sizes {
    use super::*;

    fn factory(name: &str) -> Document {
        uicore_gpui::inline::document(uicore_docs::DOCS.iter().find(|d| d.name == name).expect(name))
    }

    fn size(header: &SurfaceHeader) -> (Option<u32>, Option<u32>, i32) {
        let SurfaceHeader::Layer { size, exclusive_zone, .. } = header else { panic!("a layer header") };
        (size.width, size.height, *exclusive_zone)
    }

    /// #EDE-65: the stretched bars follow the output: a VM window resized
    /// to 1920×1080 gives the taskbar the whole bottom edge, the sidebar the
    /// rail's 56 px standing on it, the ground the full output (eDE 0.2.6
    /// kept the sizes of the start, so the taskbar sat centred with its
    /// first button mid-bar). The rail is the sidebar for good: no 272.
    #[test]
    fn the_bars_take_the_outputs_size() {
        let (taskbar, sidebar, ground) = (factory("taskbar"), factory("sidebar"), factory("ground"));
        for out in [(1280, 720), (1920, 1080)] {
            assert_eq!(size(&layer_header(&taskbar, out)), (Some(out.0), Some(40), 40), "{out:?}");
            assert_eq!(size(&layer_header(&sidebar, out)), (Some(56), Some(out.1 - 40), 56), "{out:?}");
            assert_eq!(size(&layer_header(&ground, out)), (Some(out.0), Some(out.1), -1), "{out:?}");
        }
        assert_ne!(layer_header(&taskbar, (1280, 720)), layer_header(&taskbar, (1920, 1080)), "a new size is a relayout");
    }

    /// #EDE-168: on a 1280×800 output at scale 1.5 (854×534 logical, the
    /// VM's boot size) the sound applet's 600 px reached past the top of the
    /// screen. Every taskbar popup stands on its button within the room
    /// above the taskbar (less the panel's margin), its root no taller; one
    /// that fits keeps its size, and the start menu (620) is held too.
    /// A hosted Menu (Diodon's tray dbusmenu with its whole clipboard
    /// history) opens above the panel: its room is the output less the
    /// taskbar and the panel's margin, the same as a taskbar popup's.
    #[test]
    fn a_hosted_menu_room_is_the_work_area_above_the_panel() {
        let layout = shell_layout();
        assert_eq!(hosted_menu_room((1920, 1080)), (1080 - layout.taskbar_height - layout.panel_margin) as f32);
        assert_eq!(hosted_menu_room((854, 534)), (534 - layout.taskbar_height - layout.panel_margin) as f32);
        assert_eq!(hosted_menu_room((10, 10)), 1.0, "never zero");
    }

    #[test]
    fn a_taskbar_popup_never_leaves_the_work_area() {
        let room = 534 - 40 - shell_layout().panel_margin;
        let popup_height = |name: &str, out_h: u32| {
            let doc = factory(name);
            let mut header = doc.surface.clone();
            taskbar_popup_room(&mut header, (1920, out_h));
            let drawn = as_drawn(&doc, header.clone());
            let SurfaceHeader::Popup { popup, .. } = header else { panic!("{name}: a popup header") };
            let ede_ui::Body::Nested(root) = &drawn.body else { panic!("{name}: a nested body") };
            let style = root.style.clone().unwrap_or_default();
            assert_eq!(style.get("maxHeight").and_then(Value::as_u64), Some(popup.size.height as u64), "{name}: the root is never taller than its window");
            if let Some(h) = style.get("height").and_then(Value::as_u64) {
                assert!(h <= popup.size.height as u64, "{name}: root {h} in a {} window", popup.size.height);
            }
            popup.size.height
        };
        assert_eq!(popup_height("applet-sound", 534), room);
        assert_eq!(popup_height("start-menu", 534), room);
        assert_eq!(popup_height("applet-battery", 534), 360, "a popup that fits keeps its size");
        assert_eq!(popup_height("applet-network", 534), room, "#EDE-235: the network applet's 520 is held too");
        assert_eq!(popup_height("applet-network", 800), 520);
        assert_eq!(popup_height("applet-sound", 800), 600, "1280×800 logical has room for all of it");
        for d in uicore_docs::DOCS.iter() {
            let doc = factory(d.name);
            if matches!(&doc.surface, SurfaceHeader::Popup { popup, .. } if popup.parent == "taskbar") {
                assert!(popup_height(d.name, 534) <= room, "{}", d.name);
            }
        }
    }

    /// #EDE-259: on that 854×534 output an 860×620 start menu (800×638 since #AOS-50) was cut off
    /// at the right and the bottom. Like Cinnamon's, every taskbar popup
    /// shrinks to the work area: no wider than the output less the panel's
    /// margin either side, its root no wider than its window, so its columns
    /// shrink and the contents scroll. 1280×720 keeps the menu's width.
    #[test]
    fn a_taskbar_popup_fits_a_small_output() {
        let margin = shell_layout().panel_margin;
        let sized = |name: &str, out: (u32, u32)| {
            let doc = factory(name);
            let mut header = doc.surface.clone();
            taskbar_popup_room(&mut header, out);
            let drawn = as_drawn(&doc, header.clone());
            let SurfaceHeader::Popup { popup, .. } = header else { panic!("{name}: a popup header") };
            let ede_ui::Body::Nested(root) = &drawn.body else { panic!("{name}: a nested body") };
            let style = root.style.clone().unwrap_or_default();
            if let Some(w) = style.get("width").and_then(Value::as_u64) {
                assert!(w <= popup.size.width as u64, "{name}: root {w} in a {} window", popup.size.width);
            }
            (popup.size.width, popup.size.height)
        };
        assert_eq!(sized("start-menu", (854, 534)), (800, 534 - 40 - margin));
        assert_eq!(sized("start-menu", (720, 534)).0, 720 - 2 * margin, "a narrow one");
        assert_eq!(sized("start-menu", (1280, 720)), (800, 638), "1280×720 has room for all of it");
        assert_eq!(sized("sessions-panel", (854, 534)).0, 460, "a popup that fits keeps its width");
        for d in uicore_docs::DOCS.iter() {
            let doc = factory(d.name);
            if matches!(&doc.surface, SurfaceHeader::Popup { popup, .. } if popup.parent == "taskbar") {
                let (w, h) = sized(d.name, (854, 534));
                assert!(w <= 854 - 2 * margin && h <= 534 - 40 - margin, "{}: {w}×{h}", d.name);
            }
        }
    }

    /// #EXP-2024 (section 8, 6d): the pinned view of an agent space is an
    /// on-demand top layer at the bottom right, above the taskbar, that
    /// never takes the keyboard. #EDE-266: the taskbar's computer-use status
    /// icon is a Menu (the applet menu on a right click) around the button
    /// its popup document anchors at, and the taskbar may call `ede_cu`.
    #[test]
    fn the_space_view_is_a_window_and_the_tray_is_an_applet() {
        let view = factory(spaces::VIEW);
        // #EDE-352: a normal window (eDE's frame: moved, resized, to another display) the compositor knows by its app id.
        let SurfaceHeader::Window { window, functions } = &view.surface else { panic!("a window") };
        assert_eq!(window.app_id, ede_protocol::SPACE_VIEW_APP_ID);
        assert_eq!(functions, &vec!["ede_cu".to_string()]);
        let taskbar: Value = uicore_docs::doc("taskbar").unwrap().json();
        fn node<'a>(n: &'a Value, id: &str) -> Option<&'a Value> {
            if n["id"] == id {
                return Some(n);
            }
            match n {
                Value::Object(m) => m.values().find_map(|v| node(v, id)),
                Value::Array(a) => a.iter().find_map(|v| node(v, id)),
                _ => None,
            }
        }
        assert!(node(&taskbar["root"], spaces::LIST).is_none(), "the Agent spaces list is gone");
        let menu = node(&taskbar["root"], "cu_tray_menu").expect("the computer-use applet menu");
        assert_eq!((menu["component"].as_str(), menu["props"]["openOn"].as_str()), (Some("Menu"), Some("contextmenu")));
        let button = node(&taskbar["root"], "cu_tray").expect("the computer-use status icon");
        assert_eq!(button["props"]["label"], "Computer use");
        let tray = factory(spaces::TRAY);
        let SurfaceHeader::Popup { popup, functions, .. } = &tray.surface else { panic!("a popup") };
        assert_eq!((popup.parent.as_str(), popup.anchor.as_str()), ("taskbar", "cu_tray"));
        assert_eq!(functions, &vec!["ede_cu".to_string()]);
        let functions: Vec<&str> = taskbar["surface"]["functions"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
        assert!(functions.contains(&"ede_cu"));
    }

    /// #EDE-266: the tray's presses (spaces.json `tray` values).
    #[test]
    fn the_trays_presses_parse() {
        use spaces::TrayPress;
        use uicore_model::spaces::SpaceControl;
        let press = |v: Value| spaces::tray_press(&v).map(|(p, s)| (p, s));
        assert_eq!(press(json!({"action": "takeOver", "space": "space-1"})), Some((TrayPress::Control(SpaceControl::Person), Some("space-1".into()))));
        assert_eq!(press(json!({"action": "handBack"})), Some((TrayPress::Control(SpaceControl::Agent), None)));
        assert_eq!(press(json!({"action": "pause"})), Some((TrayPress::Control(SpaceControl::Paused), None)));
        assert_eq!(press(json!({"action": "resume"})), Some((TrayPress::Control(SpaceControl::Agent), None)));
        assert_eq!(press(json!({"action": "select", "space": "space-2"})), Some((TrayPress::Select("space-2".into()), Some("space-2".into()))));
        assert_eq!(press(json!({"action": "select"})), None, "a pick names its space");
        assert_eq!(press(json!({"action": "stop"})), Some((TrayPress::Stop, None)));
        assert_eq!(press(json!({"action": "nonsense"})), None);
        // #EDE-272: the popup's button names the session, the menu's item carries it.
        assert_eq!(press(json!({"action": "allow", "session": "s1"})), Some((TrayPress::Allow("s1".into()), None)));
        assert_eq!(press(json!({"action": "allow:s2"})), Some((TrayPress::Allow("s2".into()), None)));
        assert_eq!(press(json!({"action": "allow"})), None, "Allow names its session");
        assert_eq!(press(json!({"action": "allow:"})), None);
        // #EDE-340: a screen permission's Stop, from its row and from the menu.
        assert_eq!(press(json!({"action": "takeBack", "session": "s1"})), Some((TrayPress::TakeBack("s1".into()), None)));
        assert_eq!(press(json!({"action": "takeBack:s2"})), Some((TrayPress::TakeBack("s2".into()), None)));
        assert_eq!(press(json!({"action": "takeBack"})), None, "it names its session");
        assert_eq!(press(json!({"action": "stop:s2"})), None);
    }

    /// #EDE-273: System Settings is one normal window of the shell
    /// (cinnamon-settings): eDE's frame, its own taskbar entry under the
    /// start menu's System Settings, the grid's header and body filling it.
    #[test]
    fn settings_is_one_window() {
        let settings = factory("settings");
        let SurfaceHeader::Window { window, functions } = &settings.surface else { panic!("a window") };
        assert_eq!((window.title.as_str(), window.app_id.as_str(), window.size.width, window.size.height), ("System Settings", crate::system_settings::APP_ID, 1180, 820));
        assert!(functions.iter().any(|f| f == "ede_settings_nav"));
        assert!(builtin_apps(true).iter().any(|a| a.id == format!("{}.desktop", crate::system_settings::APP_ID)), "the start menu's entry names the window");
        let doc: Value = uicore_docs::doc("settings").unwrap().json();
        assert_eq!(doc["root"]["style"]["width"], "100%", "the document follows the window's size");
    }

    /// The taskbar opens before the sidebar: its exclusive zone takes the
    /// whole bottom edge, the rail stands on it.
    #[test]
    fn the_taskbar_maps_before_the_rail() {
        assert!(layer_rank(&factory("taskbar")) < layer_rank(&factory("sidebar")));
    }

    /// eDE draws the rail of the shared sidebar: the chats, none of the
    /// IDE's header, nav or corners (#EDE-65).
    #[test]
    fn the_sidebar_is_the_chats_rail() {
        let mut doc = factory("sidebar");
        drawn(&mut doc);
        let ede_ui::Body::Nested(tree) = &doc.body else { panic!("a nested sidebar") };
        let text = serde_json::to_string(tree).unwrap();
        for id in uicore_gpui::inline::EDE_SIDEBAR_PRUNED {
            assert!(!text.contains(&format!("\"id\":\"{id}\"")), "{id} is drawn");
        }
        assert!(text.contains("\"id\":\"chat_row\""));
        // Lane I's final call: a chat opens with ede_chat {sessionId}.
        let doc: Value = uicore_docs::doc("sidebar").unwrap().json();
        let row = serde_json::to_string(&doc["root"]).unwrap();
        assert!(row.contains(r#""functionCall":{"@call":"ede_chat","args":{"sessionId":{"@path":"id"}}}"#), "the rail's chat calls ede_chat {{sessionId}}");
    }

}

#[cfg(test)]
mod previews {
    use super::{popups_to_dismiss, previews_after, previews_feed, previews_under_a_menu};

    /// #EDE-237: the Exponential button's thumbnails wear each page's icon
    /// and title (the holder's window metadata); another app's its app icon.
    #[test]
    fn exponential_thumbnails_wear_their_pages_icon_and_title() {
        use uicore_model::{ShellState, ShellWindow};
        let window = |id: &str, app: &str, title: &str| ShellWindow { id: id.into(), app: app.into(), title: title.into(), focused: false, workspace: 0, minimized: false, urgent: false };
        let mut model = ShellState::default();
        model.windows = vec![window("w1", "at.exponential", "Desktop"), window("w2", "at.exponential", "EXP-1 Crash"), window("w3", "nemo", "Files"), window("w4", "at.exponential", "Unknown")];
        model.taskbar.previews = Some("at.exponential".into());
        let meta = |title: &str, icon: &str| api::bus::WindowMeta { key: title.into(), kind: "k".into(), icon: icon.into(), title: title.into(), team: Some("Exponential".into()), team_id: None };
        let holder = super::holder_windows::HolderWindows { app_id: "at.exponential".into(), windows: vec![meta("Desktop", "nav-boards"), meta("EXP-1 Crash", "ui-issue")] };
        let feed = previews_feed(&model, &holder, |_| None, |app| format!("icon:{app}"), |app| super::shell_window_concept(app).map(String::from), |id| format!("thumb:{id}"));
        let windows = feed["windows"].as_array().unwrap();
        assert_eq!(windows.len(), 3, "only the hovered app's windows");
        assert_eq!(windows[0]["concept"], "nav-boards");
        assert_eq!(windows[0]["title"], "Desktop");
        assert_eq!(windows[0]["team"], "Exponential");
        assert_eq!(windows[1]["concept"], "ui-issue");
        assert_eq!(windows[1]["thumbnail"], "thumb:w2");
        // No page told for it: the app's icon alone.
        assert_eq!((windows[0]["page"].as_bool(), windows[2]["page"].as_bool()), (Some(true), Some(false)));
        assert_eq!(windows[2]["icon"], "icon:at.exponential");
        assert_eq!(previews_feed(&ShellState::default(), &holder, |_| None, |_| String::new(), |app| super::shell_window_concept(app).map(String::from), |_| String::new())["windows"], serde_json::json!([]));
    }

    /// #EDE-363: the shell's own page windows group under one button and
    /// wear their page's icon and title.
    #[test]
    fn page_windows_wear_their_pages_icon() {
        use uicore_model::{ShellState, ShellWindow};
        let window = |id: &str, title: &str| ShellWindow { id: id.into(), app: super::pages::APP_ID.into(), title: title.into(), focused: false, workspace: 0, minimized: false, urgent: false };
        let mut model = ShellState::default();
        model.windows = vec![window("w1", "EXP-1 Crash"), window("w2", "Mobile App"), window("w3", "Loading")];
        model.taskbar.previews = Some(super::pages::APP_ID.into());
        let own = |title: &str| match title {
            "EXP-1 Crash" => Some("ui-issue"),
            "Mobile App" => Some("nav-boards"),
            _ => None,
        };
        let feed = previews_feed(&model, &Default::default(), own, |_| "icon".into(), |app| super::shell_window_concept(app).map(String::from), |_| String::new());
        let windows = feed["windows"].as_array().unwrap();
        assert_eq!(windows.iter().map(|w| w["concept"].as_str().unwrap()).collect::<Vec<_>>(), ["ui-issue", "nav-boards", "nav-apps"]);
        assert_eq!(windows.iter().map(|w| w["page"].as_bool().unwrap()).collect::<Vec<_>>(), [true, true, false]);
    }

    /// #EDE-276: ungrouped, a window's button previews that window alone.
    #[test]
    fn an_ungrouped_buttons_previews_are_its_one_window() {
        use uicore_model::{reduce, ShellEvent, ShellState, ShellWindow};
        let window = |id: &str| ShellWindow { id: id.into(), app: "nemo".into(), title: format!("Files {id}"), focused: false, workspace: 0, minimized: false, urgent: false };
        let mut model = ShellState::default();
        model.windows = vec![window("w1"), window("w2")];
        model = reduce(&model, &ShellEvent::TaskbarGrouped { grouped: false });
        model = reduce(&model, &ShellEvent::TaskbarPreviews { key: Some("w2".into()) });
        let feed = previews_feed(&model, &Default::default(), |_| None, |app| format!("icon:{app}"), |app| super::shell_window_concept(app).map(String::from), |id| format!("thumb:{id}"));
        let windows = feed["windows"].as_array().unwrap();
        assert_eq!(windows.iter().map(|w| w["id"].as_str().unwrap()).collect::<Vec<_>>(), ["w2"]);
        assert_eq!(windows[0]["icon"], "icon:nemo");
        assert_eq!(feed["app"], "w2", "the button's key");
    }

    /// #EDE-252: a menu of the taskbar opening closes the hover previews.
    #[test]
    fn a_menu_closes_the_hover_previews() {
        let layer = |kind: &str, owner: &str| -> eui_core::surface::Layer { serde_json::from_value(serde_json::json!({"layer": 1, "kind": kind, "owner": owner, "root": 0, "hosted": true, "position": "top", "class": "overlay", "frames": []})).unwrap() };
        let previews = layer("Popover", "previews.nemo");
        assert!(previews_under_a_menu(&[previews.clone()]).is_empty(), "previews alone stay");
        assert_eq!(previews_under_a_menu(&[previews, layer("Menu", "group.nemo"), layer("Popover", "agent_spaces")]), vec!["previews.nemo".to_string()]);
    }

    /// #EDE-257: a windowless button's hover shows no empty thumbnail box;
    /// once its windows are back it does.
    #[test]
    fn a_windowless_buttons_previews_never_open_empty() {
        use uicore_model::{reduce, ShellEvent, ShellState};
        let layer = |kind: &str, owner: &str| -> eui_core::surface::Layer { serde_json::from_value(serde_json::json!({"layer": 1, "kind": kind, "owner": owner, "root": 0, "hosted": true, "position": "top", "class": "overlay", "frames": []})).unwrap() };
        let owners = |layers: Vec<eui_core::surface::Layer>| layers.into_iter().map(|l| l.owner).collect::<Vec<_>>();
        let mut model = reduce(&ShellState::default(), &ShellEvent::TaskbarPin { app: "at.exponential".into() });
        let report = || vec![layer("Popover", "previews.at~1exponential"), layer("Menu", "group.nemo")];
        assert_eq!(owners(super::without_windowless_previews(&model, report())), ["group.nemo"], "the holder restarting: no windows yet");
        model = reduce(&model, &ShellEvent::WindowOpened { id: "w1".into(), app: "at.exponential".into(), title: "Home".into(), workspace: 0 });
        assert_eq!(owners(super::without_windowless_previews(&model, report())), ["group.nemo"], "its windows are not listed yet");
        model = reduce(&model, &ShellEvent::TaskbarPreviews { key: Some("at.exponential".into()) });
        assert_eq!(owners(super::without_windowless_previews(&model, report())), ["previews.at~1exponential", "group.nemo"]);
    }

    /// #EDE-89: a press on Start while a preview is open: the compositor's
    /// `popups.dismiss` for that press reaches the shell after the press
    /// opened the start menu (the main loop drains it up to 100 ms later).
    /// The menu opened after the press and stays; a popup open before it goes.
    #[test]
    fn a_press_that_opens_the_start_menu_does_not_dismiss_it() {
        let pressed_at = 1_000;
        let open = vec![("start-menu".to_string(), Some(pressed_at + 12)), ("needs-you".to_string(), Some(pressed_at - 4_000))];
        assert_eq!(popups_to_dismiss(&open, pressed_at), vec!["needs-you".to_string()]);
        // Escape in the open menu (or a press outside it) still closes it.
        assert_eq!(popups_to_dismiss(&open, pressed_at + 500), vec!["start-menu".to_string(), "needs-you".to_string()]);
        // A popup the shell has no stamp for goes, as before.
        assert_eq!(popups_to_dismiss(&[("menu".to_string(), None)], pressed_at), vec!["menu".to_string()]);
    }

    /// #EDE-75: leaving a taskbar button closes its previews (the capture
    /// thread stops with them); the next button's stay when its open came first.
    #[test]
    fn a_close_hides_only_its_own_apps_previews() {
        let (firefox, nemo) = (Some("firefox".to_string()), Some("nemo".to_string()));
        assert_eq!(previews_after(&None, firefox.clone(), true), Some(firefox.clone()));
        assert_eq!(previews_after(&firefox, firefox.clone(), false), Some(None));
        assert_eq!(previews_after(&nemo, firefox.clone(), false), None);
        assert_eq!(previews_after(&firefox, None, false), Some(None));
    }

    /// The factory taskbar tells the shell with an event (its context gets `open`).
    #[test]
    fn the_factory_previews_change_is_an_event() {
        let doc = uicore_docs::doc("taskbar").unwrap().json().to_string();
        assert!(doc.contains(r#""name":"ede_previews""#), "the event");
        assert!(!doc.contains(r#""@call":"ede_previews""#), "no function call: its args never get `open`");
    }
}

#[cfg(test)]
mod loaded_frame {
    use super::*;

    fn factory(name: &str) -> Document {
        uicore_gpui::inline::document(uicore_docs::DOCS.iter().find(|d| d.name == name).expect(name))
    }

    /// #EDE-110: an edit to a closed popup or on-demand layer is proven by
    /// loading it; the supervisor rolled it back after 2 s for want of a frame.
    #[test]
    fn a_closed_popup_or_on_demand_layer_reports_the_document_loaded() {
        for name in ["start-menu", "switcher", "settings"] {
            let doc = factory(name);
            assert_eq!(loaded_frame(false, &doc), Some(FrameLine::line_for_digest(name, &doc.digest)), "{name}");
            assert_eq!(loaded_frame(true, &doc), None, "{name}: an open surface reports its drawn frame");
        }
        assert_eq!(loaded_frame(false, &factory("taskbar")), None, "a layer that opens reports its drawn frame");
    }
}

#[cfg(test)]
mod ide_launch {
    use super::*;

    /// #AOS-53: nothing on arcOS starts the AppImage or the app's launcher
    /// entry: no shell source launches an `at.exponential` entry's Exec, and
    /// the session's device is the daemon or the holder, never the AppImage.
    #[test]
    fn nothing_launches_the_appimage() {
        let here = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let mut sources = vec![];
        for dir in [here.join("src"), here.join("../../../ede/crates/ede-session/src")] {
            for entry in std::fs::read_dir(&dir).unwrap() {
                let path = entry.unwrap().path();
                if path.extension().is_some_and(|e| e == "rs") {
                    sources.push((path.clone(), std::fs::read_to_string(&path).unwrap()));
                }
            }
        }
        assert!(sources.len() > 20, "the shell's and the session's sources are read");
        for (path, text) in &sources {
            // Spelled in parts, so this test's own source never matches.
            for banned in [["ide_", "command("], ["app_entry(&shell.borrow(), \"at.", "exponential"], ["EXPONENTIAL_APPS.iter()", ".find_map("], ["DEVICE_DESKTOP_", "ENTRIES"], ["desktop_", "exec("], ["DeviceStart::", "App"]] {
                let banned = banned.concat();
                assert!(!text.contains(&banned), "{} launches the AppImage ({banned})", path.display());
            }
        }
    }

    /// #EDE-227: with the component, saved pins of the person's own app
    /// entries become the component's, and a standalone app's window (app
    /// id `at.exponential`) groups with them: one Exponential button.
    #[test]
    fn the_persons_app_pins_and_windows_are_the_components_one_button() {
        let standalone = vec!["appimagekit_1234-Exponential".to_string(), "at.exponential".to_string(), "exponential".to_string()];
        let mut model = ShellState::default();
        for pin in ["firefox", "exponential", "appimagekit_1234-Exponential.desktop", "at.exponential", "nemo"] {
            model = reduce(&model, &ShellEvent::TaskbarPin { app: pinned_as(pin, &standalone) });
        }
        assert_eq!(model.taskbar.pinned, ["firefox", "at.exponential", "nemo"]);
        model = reduce(&model, &ShellEvent::WindowOpened { id: "w1".into(), app: "at.exponential".into(), title: "Exponential".into(), workspace: 0 });
        let buttons = uicore_model::taskbar_buttons(&model);
        assert_eq!(buttons.iter().map(|b| (b.app.as_str(), b.windows.clone())).collect::<Vec<_>>(), [("firefox", vec![]), ("at.exponential", vec!["w1".to_string()]), ("nemo", vec![])]);
        assert_eq!(pinned_as("firefox.desktop", &standalone), "firefox.desktop", "another app's pin stays");
        // A saved pin has its app's one name; Files is the file manager's own.
        let installed = uicore_data::apps::demo();
        assert_eq!(saved_as(&installed, "firefox.desktop", &standalone), "firefox");
        assert_eq!(saved_as(&installed, "at.exponential.files.desktop", &standalone), "nemo");
        assert_eq!(saved_as(&builtin_apps(true), "at.exponential.files", &standalone), "at.exponential.files");
        let mut nautilus = uicore_data::apps::demo();
        nautilus.iter_mut().filter(|a| a.id.starts_with("nemo")).for_each(|a| a.id = "org.gnome.Nautilus.desktop".into());
        assert_eq!(saved_as(&nautilus, "at.exponential.files", &standalone), "org.gnome.Nautilus", "GNOME's is Files too");
        // Not in the favourites either: the start menu lists no entry of it.
        let apps = [uicore_model::StartMenuApp { id: "firefox".into(), name: "Firefox".into(), comment: String::new(), categories: vec![], keywords: String::new() }];
        let mut menu = model.clone();
        menu.start_menu.category = "favourites".into();
        assert_eq!(uicore_model::start_menu_apps(&menu, &apps, &model.taskbar.pinned).into_iter().map(|a| a.id).collect::<Vec<_>>(), ["firefox"]);
    }
}

#[cfg(test)]
mod right_click_menus {
    use serde_json::{json, Value};

    fn labels(menu: &Value) -> Vec<&str> {
        menu.as_array().unwrap().iter().map(|i| i["label"].as_str().unwrap_or("—")).collect()
    }

    /// #AOS-34: what an app offers in the start menu; the shell's own pages
    /// have no desktop entry, so nothing of a file.
    #[test]
    fn an_apps_menu_follows_its_state() {
        assert_eq!(labels(&super::app_menu(false, false, true, true)), ["Add to panel", "Add to desktop", "Add to favourites", "—", "Properties", "Uninstall"]);
        assert_eq!(labels(&super::app_menu(true, true, true, false)), ["Remove from panel", "Add to desktop", "Remove from favourites", "—", "Properties"]);
        assert_eq!(labels(&super::app_menu(true, false, false, true)), ["Remove from panel", "Add to favourites"]);
    }

    #[test]
    fn the_sound_menu_shows_what_is_muted() {
        let menu = super::sound_menu(&json!({"muted": true, "micMuted": false}));
        assert_eq!(labels(&menu), ["Mute output", "Mute microphone", "—", "Sound settings"]);
        assert_eq!((menu[0]["checked"].as_bool(), menu[1]["checked"].as_bool()), (Some(true), Some(false)));
    }

    /// Every `page:<id>` of the panel's menus is a module of System Settings.
    #[test]
    fn the_applets_menus_open_pages_that_exist() {
        let modules: Vec<String> = crate::start_menu::settings_modules().iter().map(|m| m.id.clone()).collect();
        let taskbar = uicore_docs::doc("taskbar").expect("the taskbar").json().to_string();
        let pages: Vec<&str> = taskbar.split("page:").skip(1).filter_map(|rest| rest.split('"').next()).chain(["sound", "backgrounds", "display", "desktop"]).collect();
        assert!(pages.len() > 8, "{pages:?}");
        for page in pages {
            assert!(modules.iter().any(|m| m == page), "no settings page {page}: {modules:?}");
        }
    }
}

#[cfg(test)]
mod start_menu_document {
    use serde_json::Value;

    fn node<'a>(n: &'a Value, id: &str) -> Option<&'a Value> {
        if n.get("id").and_then(Value::as_str) == Some(id) {
            return Some(n);
        }
        match n {
            Value::Object(m) => m.values().find_map(|v| node(v, id)),
            Value::Array(a) => a.iter().find_map(|v| node(v, id)),
            _ => None,
        }
    }

    fn call(n: &Value) -> (&str, &Value) {
        let f = &n["on"]["press"]["functionCall"];
        (f["@call"].as_str().unwrap_or_default(), &f["args"])
    }

    /// #AOS-50: Cinnamon's layout: the search on top, the categories, the
    /// contents, the places, the person and the session's buttons below.
    #[test]
    fn the_start_menu_is_cinnamons_and_no_switcher() {
        let doc: Value = uicore_docs::doc("start-menu").expect("the start menu").json();
        let root = &doc["root"];
        let foot = node(root, "foot").expect("the foot");
        for (id, f) in [("spaces", "ede_cu"), ("lock", "ede_lock"), ("logout", "ede_logout")] {
            assert_eq!(call(node(foot, id).expect(id)).0, f, "{id}");
        }
        assert!(node(foot, "power").is_some() && node(foot, "person").is_some());
        assert!(node(node(root, "top").unwrap(), "search").is_some(), "the search on top");
        for (id, path) in [("categories", "categories"), ("rows", "lines"), ("places", "places")] {
            assert_eq!(node(root, id).expect(id)["template"]["path"], format!("/shell/startMenu/nav/{path}"), "{id}");
        }
        let hover = &node(root, "category").unwrap()["on"]["hover"]["functionCall"];
        assert_eq!((hover["@call"].as_str(), &hover["args"]), (Some("ede_start_menu"), &serde_json::json!({"category": {"@path": "id"}})), "a hovered category switches, the text stays");
        assert_eq!(call(node(root, "category_row").unwrap()).1["query"], "", "a pressed one ends the search");
        for id in ["row_item", "row_app", "place_row"] {
            let (f, args) = call(node(root, id).expect(id));
            assert_eq!((f, &args["open"]), ("ede_start_menu", &serde_json::json!({"@path": "id"})), "{id}");
        }
        let text = doc.to_string();
        assert!(!text.contains("ede_switcher") && !text.contains("/shell/switcher"), "no team switcher (#EDE-238)");
    }

    /// #EXP-2782: no account or team switcher anywhere: no document calls
    /// `ede_switcher` or reads `/shell/switcher` (the Alt+Tab window
    /// switcher reads `/switcher`); Connect is `ede_connect {action: begin}`.
    #[test]
    fn no_document_has_an_account_switcher() {
        for doc in uicore_docs::DOCS {
            let text = doc.json().to_string();
            assert!(!text.contains("ede_switcher") && !text.contains("/shell/switcher"), "{}", doc.name);
            assert!(!text.contains("switcher_menu"), "{}", doc.name);
        }
        let settings = uicore_docs::doc("settings").expect("settings").json().to_string();
        assert!(settings.contains("ede_connect"), "Connect Exponential");
    }

    /// #EXP-2782: a Local desktop opens and closes; the login is none open.
    #[test]
    fn a_local_desktop_opens_and_closes_with_no_team_current() {
        use uicore_model::{reduce, ShellEvent, ShellState};
        let desktops = vec![uicore_model::LocalDesktop::new("d1", "Local"), uicore_model::LocalDesktop::new("d2", "Work")];
        let mut model = reduce(&ShellState::default(), &ShellEvent::LocalSet { desktops });
        assert_eq!(model.local.open, None, "the initial desktop is gone: the login");
        model = reduce(&model, &ShellEvent::LocalOpen { id: "d2".into() });
        assert_eq!(model.local.open_desktop().map(|d| d.name.as_str()), Some("Work"));
        model = reduce(&model, &ShellEvent::LocalOpen { id: "t1".into() });
        assert_eq!(model.local.open.as_deref(), Some("d2"), "a team is never opened");
        model = reduce(&model, &ShellEvent::LocalClose);
        assert_eq!(model.local.open, None);
        let feed = uicore_data::shell_feed(&model, &[], &[]);
        assert_eq!(feed["local"]["name"], "");
        assert!(feed.get("switcher").is_none());
    }

    /// #EDE-214: every tray popup's settings link opens Settings on its own
    /// page (one the nav lists, its group open), never the first one.
    #[test]
    fn the_tray_popups_settings_links_name_their_page() {
        let settings = uicore_docs::doc("settings").expect("settings").json().to_string();
        for (applet, id, page) in [("applet-sound", "sound_settings", "sound"), ("applet-network", "network_settings", "network"), ("applet-battery", "power_settings", "power-management"), ("applet-bluetooth", "bluetooth_settings", "bluetooth"), ("applet-calendar", "datetime_settings", "date-and-time")] {
            let doc: Value = uicore_docs::doc(applet).expect(applet).json();
            let (f, args) = call(node(&doc["root"], id).expect(id));
            assert_eq!((f, args["name"].as_str(), args["page"].as_str()), ("ede_open_document", Some("settings"), Some(page)), "{applet}");
            let mut nav = crate::system_settings::Nav::default();
            let module = nav.step(&uicore_model::settings::SettingsEvent::Link { target: page.into() }).state.module;
            assert!(!module.is_empty(), "{page} lands on a module");
            assert!(settings.contains(&format!("\"b\":\"{module}\"")), "{module} is a module of the window");
        }
    }

    /// #EDE-92: the rows draw the shell's selection with the Row's selected
    /// state; Enter in the search box asks the shell to open it.
    #[test]
    fn the_start_menu_selects_a_row_and_enter_opens_it() {
        let source = uicore_docs::doc("start-menu").expect("the start menu").source;
        let doc: Value = uicore_docs::doc("start-menu").expect("the start menu").json();
        let root = &doc["root"];
        for id in ["row_item", "row_app", "place_row", "category_row"] {
            assert_eq!(node(root, id).expect(id)["props"]["selected"], serde_json::json!({"@path": "selected"}), "{id}");
        }
        let submit = &node(root, "search").expect("the search box")["on"]["submit"]["functionCall"];
        assert_eq!((submit["@call"].as_str(), &submit["args"]), (Some("ede_start_menu"), &serde_json::json!({"activate": true})));
        assert!(source.lines().any(|l| l.starts_with('#') && l.contains("#EDE-92")), "the document says what the keys do");
        assert_eq!(doc.to_string().matches("\"activate\"").count(), 1, "only the search box opens the selection");
    }
}


#[cfg(test)]
mod start_menu_apps {
    use super::*;

    /// #851 took `ede_launch` from the menu's document, and no app started.
    #[test]
    fn an_app_of_the_start_menu_starts_though_its_document_may_not_launch() {
        let doc = uicore_gpui::inline::document(uicore_docs::DOCS.iter().find(|d| d.name == "start-menu").expect("start-menu"));
        let listed = |name: &str| doc.surface.functions().iter().any(|f| f == name);
        let press = FunctionCallEvent { surface_id: "start-menu".into(), component_id: "app".into(), name: "ede_start_menu".into(), args: json!({"open": "app:xed.desktop"}) };
        assert!(Caller::Document.may(|| listed(&press.name)));
        let (launch, caller) = start_menu_launch("xed.desktop", &press);
        assert_eq!((launch.name.as_str(), &launch.args), ("ede_launch", &json!({"app": "xed.desktop"})));
        assert!(caller.may(|| listed(&launch.name)));
        assert!(!Caller::Document.may(|| listed(&launch.name)), "the document itself may not");
    }
}

#[cfg(test)]
mod failed_actions {
    #[test]
    fn a_failed_send_toasts_the_fixture_s_title_with_the_server_s_sentence() {
        let toast = super::failed_toast("send", "the message", " The session ended. ", 7);
        assert_eq!((toast.summary.as_str(), toast.body.as_str(), toast.app.as_str()), ("Couldn't send the message", "The session ended.", "Exponential"));
        assert!(toast.expires_at.is_some(), "a toast, not a sticky notification");
        let dump = super::failed_toast("answer", "the question", "{\"code\":\"CONFLICT\"}", 7);
        assert_eq!((dump.summary.as_str(), dump.body.as_str()), ("Couldn't answer the question", ""));
        assert_ne!(toast.id, dump.id, "each its own id");
    }

    /// #EDE-182: a cancelled polkit prompt and timedated's refusal reach
    /// the failed action's toast; a change timedated took toasts nothing.
    #[test]
    fn a_refused_date_and_time_change_toasts() {
        use crate::settings_pages::{
            apply_time,
            fake_timedated::{serve, Answer},
            TimeChange,
        };
        let toast_for = |answer: Answer, change: TimeChange| {
            let (_bus, _daemon, client, _) = serve(answer);
            super::time_toast(&change, &apply_time(&client, &change), 7).map(|t| (t.summary, t.body))
        };
        assert_eq!(toast_for(Answer::Cancelled, TimeChange::Ntp(true)), Some(("Couldn't turn on automatic time".into(), "Permission denied".into())));
        assert_eq!(toast_for(Answer::Cancelled, TimeChange::Ntp(false)), Some(("Couldn't turn off automatic time".into(), "Permission denied".into())));
        assert_eq!(toast_for(Answer::Fails, TimeChange::TimeZone("Asia/Tokyo".into())), Some(("Couldn't change the time zone".into(), "Invalid or not installed time zone 'Asia/Tokyo'".into())));
        assert_eq!(toast_for(Answer::Takes, TimeChange::Ntp(true)), None);
    }
}

#[cfg(test)]
mod keep_connected_tests {
    use super::*;

    /// #EDE-225: a connection that drops once is made again (after the
    /// first wait), and the session runs on it; a session that says stop
    /// ends the loop.
    #[test]
    fn a_dropped_connection_is_made_again() {
        let mut tries = vec![Err("no socket"), Ok(1), Ok(2)].into_iter();
        let (mut sleeps, mut ran) = (Vec::new(), Vec::new());
        keep_connected("test", || tries.next().expect("no connect after the stop"), |d| sleeps.push(d), |c: i32| {
            ran.push(c);
            // The first connection drops; the shell's channel goes on the second.
            c == 1
        });
        assert_eq!(ran, [1, 2], "the session ran again on the new connection");
        assert_eq!(sleeps, [Duration::from_secs(1), Duration::from_secs(1)]);
    }

    /// No compositor for a while: the waits double to 10 s, and a
    /// connection that held starts them at 1 s again.
    #[test]
    fn the_waits_back_off_and_reset_once_a_connection_held() {
        let mut tries = vec![Err("down"), Err("down"), Err("down"), Err("down"), Err("down"), Ok(1), Err("down"), Ok(2)].into_iter();
        let mut sleeps = Vec::new();
        keep_connected("test", || tries.next().unwrap(), |d| sleeps.push(d.as_secs()), |c: i32| c == 1);
        assert_eq!(sleeps, [1, 2, 4, 8, 10, 1, 1]);
    }
}

/// #EDE-316: trust in a person-only document is judged on `source` as
/// loaded; the drawing helpers change the header and the tree, never
/// `source`, so a drawn built-in document stays trusted, and a helper that
/// did change `source` makes it fail closed.
#[cfg(test)]
mod person_only_drawn {
    use super::*;

    #[test]
    fn the_drawing_helpers_keep_the_judged_source() {
        let built_in = uicore_docs::doc("taskbar").unwrap().json();
        let factory = |n: &str| (n == "applet-secrets").then(|| built_in.clone());
        let doc = ede_ui::validate_document("applet-secrets", &built_in).expect("validates");
        assert!(person_only::sees_with(&doc, factory));
        for out in [(1280, 720), (1920, 1080)] {
            let header = layer_header(&doc, out);
            let drawn = as_drawn(&doc, header.clone());
            assert_eq!(drawn.source, doc.source, "as_drawn keeps source");
            assert!(person_only::sees_with(&drawn, factory), "{out:?}");
            if let Some(relaid) = relaid(&doc, header) {
                assert_eq!(relaid.source, doc.source, "relaid keeps source");
                assert!(person_only::sees_with(&relaid, factory));
            }
        }
        let mut changed = as_drawn(&doc, doc.surface.clone());
        changed.source["data"] = json!({"x": 1});
        assert!(!person_only::sees_with(&changed, factory), "a changed source fails closed");
        // The pruning helper is the sidebar's alone, never a person-only document's.
        assert!(!person_only::DOCUMENTS.iter().any(|d| *d == "sidebar" || NOT_DRAWN.contains(d)));
    }
}
