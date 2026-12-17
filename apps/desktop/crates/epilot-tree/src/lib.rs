//! #EDE-27: Computer Use's accessibility tree (phase 1 of #EXP-2784,
//! `docs/spec/app-wrappers.md` sections 3.4, 4 and 12).
//!
//! Pixels say where a button is; the tree says what it is. This crate reads
//! the controls of the apps in an agent space and acts on them by meaning:
//!
//! - **A neutral model** ([`Node`], [`Snapshot`]): a role by AccessKit's
//!   names ([`Role`]), a name, a description, a toolkit id where one exists
//!   (Chromium's DOM `id`), [`State`]s, text, a value, actions, attributes,
//!   window-local bounds and children. Serializable as JSON.
//! - **[`TreeBackend`]**: list the apps, take a scoped [`Snapshot`] to a
//!   depth, [`act`](TreeBackend::act) on a node, read a [`Table`], read the
//!   focus, watch an app's [`TreeEvent`]s. Typed errors ([`TreeError`]).
//! - **The AT-SPI backend** ([`atspi::AtspiBackend`], Linux): one space's
//!   accessibility bus, read in pipelined batches.
//! - **The recorded backend** ([`recorded::RecordedBackend`]): a snapshot
//!   from JSON served back, for tests on every platform.
//! - **The text rendering** ([`render`]): a bounded, readable listing of a
//!   snapshot with an index per node, for a model to read and point back at.
//!
//! What it is not: the action ladder (semantic, then keys, then pointer),
//! locators, waiting and verifying. Those are the wrapper runtime's
//! (`epilot-wrap`). [`TreeBackend::act`] says honestly whether the toolkit
//! took an action; [`TreeBackend::focus`] says where the keyboard is, so a
//! caller can fall back to keys or the pointer.
//!
//! **Node references** ([`NodeRef`]) are valid only while the backend's
//! apps live, and only for the backend that handed them out. A caller
//! resolves again (a role and a name in a scope) instead of storing one:
//! Qt reorders siblings at run time and has no stable ids (measured).
//!
//! **Protected apps**: the compositor keeps them off a space's
//! accessibility bus (eDE: while a protected app runs in a space, that
//! space has no accessibility bus at all). [`Guard`] is the second layer
//! here: given the compositor's word on every process of the space, it
//! fails closed (a process it does not know, or whose pid cannot be read,
//! is protected); a protected app's tree is never read and its nodes never
//! acted on ([`TreeError::Protected`]), also when another app's tree points
//! at them. A password field's text is never read ([`Role::PasswordInput`]).
//!
//! **App text is untrusted** ([`text`]): every string an app hands over
//! (names, descriptions, ids, attributes, text, action names, errors) is
//! cleaned on read (control characters, line and bidi separators dropped,
//! length capped) and quoted with escapes when rendered, so an app cannot
//! forge lines of a listing.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

#[cfg(target_os = "linux")]
pub mod atspi;
pub mod recorded;
pub mod render;
pub mod text;

/// A node's role, by AccessKit's names (`accesskit::Role`), so a tree reads
/// the same whatever toolkit or platform it came from. AT-SPI's roles map
/// onto these ([`atspi`]); what has no counterpart is [`Role::Unknown`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Role {
    #[default]
    Unknown,
    Alert,
    AlertDialog,
    Application,
    Article,
    Audio,
    Blockquote,
    Button,
    Canvas,
    Caption,
    Cell,
    CheckBox,
    ColorWell,
    ColumnHeader,
    ComboBox,
    Comment,
    ContentDeletion,
    ContentInsertion,
    DateInput,
    Definition,
    DescriptionList,
    Dialog,
    Directory,
    Document,
    Embed,
    Figure,
    Footer,
    Form,
    GenericContainer,
    Grid,
    Group,
    Header,
    Heading,
    Image,
    Label,
    Link,
    List,
    ListBox,
    ListBoxOption,
    ListItem,
    Log,
    Mark,
    Marquee,
    Math,
    Menu,
    MenuBar,
    MenuItem,
    MenuItemCheckBox,
    MenuItemRadio,
    Meter,
    MultilineTextInput,
    Note,
    Pane,
    Paragraph,
    PasswordInput,
    ProgressIndicator,
    RadioButton,
    Region,
    Row,
    RowHeader,
    ScrollBar,
    ScrollView,
    Section,
    Separator,
    Slider,
    SpinButton,
    Splitter,
    Status,
    Subscript,
    Suggestion,
    Superscript,
    Switch,
    Tab,
    TabList,
    TabPanel,
    Table,
    Term,
    Terminal,
    TextInput,
    Timer,
    Toolbar,
    Tooltip,
    Tree,
    TreeGrid,
    TreeItem,
    Video,
    Window,
}

impl Role {
    /// A container that says nothing by itself: the text rendering lifts
    /// its children when it has no name and no action.
    pub fn is_plain_container(self) -> bool {
        matches!(self, Role::GenericContainer | Role::Pane | Role::ScrollView | Role::Section | Role::Unknown | Role::Group)
    }

    /// A top-level window of an app.
    pub fn is_window(self) -> bool {
        matches!(self, Role::Window | Role::Dialog | Role::AlertDialog)
    }

    /// Its AccessKit name in snake case (`MenuItemCheckBox` = `menu_item_check_box`).
    pub fn snake(self) -> String {
        let name = serde_json::to_value(self).ok().and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default();
        let mut out = String::with_capacity(name.len() + 4);
        for (i, ch) in name.chars().enumerate() {
            if ch.is_ascii_uppercase() {
                if i > 0 {
                    out.push('_');
                }
                out.push(ch.to_ascii_lowercase());
            } else {
                out.push(ch);
            }
        }
        out
    }
}

/// What a node is now. The toolkit's own set, normalised (AT-SPI's
/// `sensitive` and `enabled` both read as [`State::Enabled`]). No toolkit
/// sets [`State::Modal`] (measured): a dialog is a new top-level node.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Active,
    Busy,
    Checkable,
    Checked,
    Collapsed,
    Default,
    Editable,
    Enabled,
    Expandable,
    Expanded,
    Focusable,
    Focused,
    HasPopup,
    Invalid,
    /// Neither checked nor not (a tri-state check box).
    Mixed,
    Modal,
    Multiline,
    Multiselectable,
    Pressed,
    ReadOnly,
    Required,
    Selectable,
    Selected,
    /// Mapped on screen as far as the toolkit knows (also when covered).
    Showing,
    Visible,
    Visited,
}

/// A rectangle in the node's window: its top left is the window's.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl Rect {
    /// Its centre (app-supplied numbers: saturating, never overflowing).
    pub fn center(&self) -> (i32, i32) {
        (self.x.saturating_add(self.width / 2), self.y.saturating_add(self.height / 2))
    }

    /// Whether `point` lies inside it.
    pub fn contains(&self, (x, y): (i32, i32)) -> bool {
        x >= self.x && y >= self.y && x < self.x.saturating_add(self.width) && y < self.y.saturating_add(self.height)
    }
}

/// A numeric value (a slider, a spin button, a progress bar).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Value {
    pub current: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max: Option<f64>,
    /// The toolkit's words for it ("75 %"), when it has any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
}

/// A node of one backend's session: its app (AT-SPI: the app's unique
/// name on the accessibility bus) and its path. Valid while that app runs
/// and only for the backend that handed it out; never stored by callers.
/// On the wire one string, the app followed by the path (`:1.5/org/a11y/atspi/accessible/12`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct NodeRef {
    pub app: String,
    pub path: String,
}

impl NodeRef {
    pub fn new(app: impl Into<String>, path: impl Into<String>) -> Self {
        Self { app: app.into(), path: path.into() }
    }
}

impl std::fmt::Display for NodeRef {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}{}", self.app, self.path)
    }
}

impl std::str::FromStr for NodeRef {
    type Err = TreeError;

    fn from_str(s: &str) -> Result<Self, TreeError> {
        let at = s.find('/').ok_or_else(|| TreeError::Invalid(format!("not a node reference: {s}")))?;
        Ok(NodeRef::new(&s[..at], &s[at..]))
    }
}

impl Serialize for NodeRef {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for NodeRef {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        text.parse().map_err(serde::de::Error::custom)
    }
}

/// One node and what it holds, children included (to the snapshot's depth).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Node {
    #[serde(rename = "ref")]
    pub node: NodeRef,
    pub role: Role,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    /// The toolkit's id, where it has one that stays (Chromium's DOM `id`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub states: Vec<State>,
    /// Its text (an entry's, a paragraph's), cut at the snapshot's limit;
    /// never a password field's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<Value>,
    /// The toolkit's action names (`click`, `activate`, `expand or contract`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub actions: Vec<String>,
    /// What else the toolkit says about it (`tag`, `class`, `xml-roles`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub attributes: BTreeMap<String, String>,
    /// Where it is in its window (window-local; Wayland toolkits report no
    /// more). Its window's place in the space plus these = a point of the
    /// space's pointer ([`place`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bounds: Option<Rect>,
    /// What it can do besides actions: `text` (EditableText), `selection`,
    /// `table`, `value`, `component` (focus, scroll).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub supports: Vec<Capability>,
    /// A protected app's node: listed, never read further.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub protected: bool,
    /// How many children it has where they were not read (the depth, the
    /// node or child limit, a child that went or could not be read).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unread_children: Option<u32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<Node>,
}

impl Node {
    pub fn has(&self, state: State) -> bool {
        self.states.contains(&state)
    }

    /// Every node of this subtree, itself first (depth first).
    pub fn walk(&self) -> Vec<&Node> {
        let mut out = vec![self];
        let mut at = 0;
        while at < out.len() {
            let node = out[at];
            out.splice(at + 1..at + 1, node.children.iter());
            at += 1;
        }
        out
    }

    /// The node `node` in this subtree.
    pub fn find(&self, node: &NodeRef) -> Option<&Node> {
        if &self.node == node {
            return Some(self);
        }
        self.children.iter().find_map(|child| child.find(node))
    }

    pub fn find_mut(&mut self, node: &NodeRef) -> Option<&mut Node> {
        if &self.node == node {
            return Some(self);
        }
        self.children.iter_mut().find_map(|child| child.find_mut(node))
    }

    /// Its children's count, read or not.
    pub fn child_count(&self) -> usize {
        self.children.len() + self.unread_children.unwrap_or(0) as usize
    }
}

/// What a node can do besides its named actions.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Capability {
    /// Its text can be set (AT-SPI EditableText).
    Text,
    /// It selects among its children (AT-SPI Selection).
    Selection,
    /// It is a table ([`TreeBackend::table`]).
    Table,
    /// Its value can be read and set.
    Value,
    /// It takes the focus and scrolls itself into view (AT-SPI Component).
    Component,
}

/// A subtree, read at one moment to a depth.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Snapshot {
    pub root: Node,
    /// How many nodes it holds.
    pub nodes: usize,
    /// A limit cut it short (the backend's node limit, a node's child
    /// limit); the depth limit alone does not count.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub truncated: bool,
    /// Apps that did not answer in time: left out, the rest read.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skipped: Vec<String>,
}

impl Snapshot {
    pub fn new(root: Node, truncated: bool) -> Self {
        let nodes = root.walk().len();
        Self { root, nodes, truncated, skipped: Vec::new() }
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).expect("a snapshot is JSON")
    }

    pub fn from_json(json: &str) -> Result<Self, TreeError> {
        serde_json::from_str(json).map_err(|e| TreeError::Invalid(format!("not a snapshot: {e}")))
    }
}

/// What a [`TreeBackend::snapshot`] reads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Scope {
    /// Every app and its windows.
    Desktop,
    /// One app (its root node, from [`TreeBackend::apps`]).
    App(NodeRef),
    /// One node and what is under it.
    Node(NodeRef),
}

/// An app on the bus ([`TreeBackend::apps`]).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AppInfo {
    /// Its root node: [`Scope::App`].
    pub node: NodeRef,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pid: Option<u32>,
    /// `GTK`, `Qt`, `Chromium`, …
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub toolkit: Option<String>,
    /// Protected ([`Guard`]): nothing of it is read or driven.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub protected: bool,
    /// Its top-level windows (none for a protected app).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub windows: Vec<WindowNode>,
}

/// A top-level window of an app, as its toolkit names it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WindowNode {
    pub node: NodeRef,
    pub role: Role,
    pub name: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub states: Vec<State>,
}

/// What to do to a node ([`TreeBackend::act`]).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum Action {
    /// Press a button, activate a menu item, follow a link, toggle a check box.
    Press,
    /// Replace an editable text's contents.
    SetText { text: String },
    /// Select it in its list, table or tab list.
    Select,
    Expand,
    Collapse,
    /// Give it the keyboard.
    Focus,
    ScrollIntoView,
}

impl Action {
    pub fn name(&self) -> &'static str {
        match self {
            Action::Press => "press",
            Action::SetText { .. } => "set_text",
            Action::Select => "select",
            Action::Expand => "expand",
            Action::Collapse => "collapse",
            Action::Focus => "focus",
            Action::ScrollIntoView => "scroll_into_view",
        }
    }
}

/// What [`TreeBackend::act`] did: what the toolkit was asked, and whether
/// it said it took it. `accepted` is the toolkit's word only: Qt's
/// selection says yes and often does not follow (measured), GTK4 drops a
/// click under 300 ms after the last. A caller verifies by what changed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActOutcome {
    pub accepted: bool,
    /// The call made (`Action.DoAction(click)`, `EditableText.SetTextContents`),
    /// or `none: already expanded`.
    pub via: String,
}

/// A table's contents ([`TreeBackend::table`]).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Table {
    /// The column headers (empty strings where a column has none).
    pub columns: Vec<String>,
    pub rows: Vec<Vec<Cell>>,
    /// The rows the table has, read or not.
    pub row_count: usize,
    /// Rows were left unread (the backend's row limit).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub truncated: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Cell {
    pub text: String,
    pub node: NodeRef,
}

/// Something changed in an app ([`TreeBackend::events`]).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TreeEvent {
    pub kind: EventKind,
    pub node: NodeRef,
    /// The toolkit's detail: `add`/`remove` for children, the state's name
    /// for a state, `insert`/`delete` for text.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub detail: String,
    /// A state turned on (1) or off (0); an index or offset otherwise.
    #[serde(default)]
    pub value: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EventKind {
    ChildrenChanged,
    TextChanged,
    StateChanged,
    WindowCreated,
    WindowActivated,
}

/// The events of one app, as they come ([`TreeBackend::events`]). Dropping
/// it stops the watch.
pub struct EventStream {
    receiver: std::sync::mpsc::Receiver<TreeEvent>,
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl EventStream {
    /// A stream fed by `receiver`; `stop` turns true when it is dropped.
    pub fn new(receiver: std::sync::mpsc::Receiver<TreeEvent>, stop: std::sync::Arc<std::sync::atomic::AtomicBool>) -> Self {
        Self { receiver, stop }
    }

    /// The next event within `timeout`; `None` = none came.
    pub fn next(&self, timeout: std::time::Duration) -> Option<TreeEvent> {
        self.receiver.recv_timeout(timeout).ok()
    }

    /// What came already, without waiting.
    pub fn drain(&self) -> Vec<TreeEvent> {
        self.receiver.try_iter().collect()
    }
}

impl Drop for EventStream {
    fn drop(&mut self) {
        self.stop.store(true, std::sync::atomic::Ordering::SeqCst);
    }
}

/// Why a tree call failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TreeError {
    /// The accessibility bus cannot be reached (nothing runs, no AT-SPI).
    Unavailable(String),
    /// The node's app is protected: its tree is not read, its nodes not driven.
    Protected { app: String },
    /// The node or its app is gone (closed, or a reference of an older tree).
    Gone,
    /// The node has no way to do this (no such interface or action).
    Unsupported { action: String, role: Role },
    /// A malformed call (a bad reference, an empty text where one is needed).
    Invalid(String),
    /// The toolkit answered with an error.
    Toolkit(String),
    /// The toolkit did not answer in time.
    Timeout,
}

impl std::fmt::Display for TreeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            TreeError::Unavailable(why) => write!(f, "the accessibility tree cannot be read: {why}"),
            TreeError::Protected { app } => write!(f, "{} is a protected app: its controls are never read or driven", text::quoted(app, 80)),
            TreeError::Gone => write!(f, "that control is gone (its app closed it): take a new snapshot"),
            TreeError::Unsupported { action, role } => write!(f, "a {} cannot {action} through its accessibility interface: use keys or the pointer", role.snake()),
            TreeError::Invalid(why) => write!(f, "{why}"),
            TreeError::Toolkit(why) => write!(f, "the app refused: {}", text::quoted(why, 200)),
            TreeError::Timeout => write!(f, "the app did not answer in time"),
        }
    }
}

impl std::error::Error for TreeError {}

/// What a snapshot reads of each node beyond its role, name, id, states,
/// text, value, attributes, capabilities and children (#EXP-2840): a
/// reader that never shows a description, points at a node or names its
/// actions (the wrapper runtime's locators) asks for less and pays less.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fields {
    pub description: bool,
    /// [`Node::bounds`].
    pub bounds: bool,
    /// [`Node::actions`].
    pub actions: bool,
}

impl Fields {
    /// Everything a node has: what [`TreeBackend::snapshot`] reads.
    pub const ALL: Fields = Fields { description: true, bounds: true, actions: true };
    /// What locating and reading content needs: no description, bounds
    /// or actions.
    pub const CONTENT: Fields = Fields { description: false, bounds: false, actions: false };
}

impl Default for Fields {
    fn default() -> Self {
        Fields::ALL
    }
}

/// Reads and drives the accessibility tree of one desktop (an agent
/// space's). Every call resolves its node again; nothing is cached
/// across calls but the backend's connection.
pub trait TreeBackend: Send + Sync {
    /// The apps on the bus and their top-level windows.
    fn apps(&self) -> Result<Vec<AppInfo>, TreeError>;
    /// `scope` and what is under it, `max_depth` levels down (0 = the
    /// scope's node alone), within the backend's node limit.
    fn snapshot(&self, scope: &Scope, max_depth: u32) -> Result<Snapshot, TreeError>;
    /// [`TreeBackend::snapshot`] that need read no more of each node than
    /// `fields` (it may read more: a backend that cannot leave a field out
    /// reads it). The tree, its children, `unread_children`, `truncated`
    /// and `skipped` are exactly what `snapshot` would say.
    fn snapshot_fields(&self, scope: &Scope, max_depth: u32, fields: Fields) -> Result<Snapshot, TreeError> {
        let _ = fields;
        self.snapshot(scope, max_depth)
    }
    /// Does `action` to `node` through the toolkit, and says whether the
    /// toolkit took it.
    fn act(&self, node: &NodeRef, action: &Action) -> Result<ActOutcome, TreeError>;
    /// The table at `node` (a table, grid or tree grid): headers and rows.
    fn table(&self, node: &NodeRef) -> Result<Table, TreeError>;
    /// The node that has the keyboard, in the active window; `None` = none.
    fn focus(&self) -> Result<Option<NodeRef>, TreeError>;
    /// The events of the app whose root is `app` from now on.
    fn events(&self, app: &NodeRef) -> Result<EventStream, TreeError>;
    /// What `node` is now and where it sits: to check, before acting on a
    /// listed node, that it is still the one that was listed.
    fn locate(&self, node: &NodeRef) -> Result<Located, TreeError>;
}

/// [`TreeBackend::locate`]'s answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Located {
    pub role: Role,
    pub name: String,
    /// Its parent; `None` = unknown or none.
    pub parent: Option<NodeRef>,
    /// Its place among its parent's children; `None` = unknown.
    pub index: Option<u32>,
}

/// What is never read or driven, the second layer behind the compositor's
/// (which keeps protected apps off a space's bus): protected processes,
/// names (compared without case), and the compositor's word on every
/// process of the desktop.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Guard {
    pub identities: Vec<String>,
    pub pids: Vec<u32>,
    /// Every process of the desktop and whether it is protected, as the
    /// compositor classified them. `Some` = fail closed: a process not on
    /// it (started since, or not the desktop's) or without a readable pid
    /// is protected. `None` = no such word (a recorded tree, a test).
    pub processes: Option<Vec<(u32, bool)>>,
}

impl Guard {
    /// An app known by `pid` and these `names` (its executable's, its
    /// toolkit's application name) is protected.
    pub fn protects(&self, pid: Option<u32>, names: &[&str]) -> bool {
        if let Some(processes) = &self.processes {
            match pid.and_then(|pid| processes.iter().find(|(known, _)| *known == pid)) {
                None | Some((_, true)) => return true,
                Some((_, false)) => {}
            }
        }
        pid.is_some_and(|pid| self.pids.contains(&pid)) || names.iter().filter(|name| !name.is_empty()).any(|name| self.identities.iter().any(|id| id.eq_ignore_ascii_case(name)))
    }
}

/// One window's place in the space and the process it belongs to (the
/// compositor's `space_accessibility` windows).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WindowPlace {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pid: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    /// Where its surface's top left is (client-side shadows included): the
    /// origin of the toolkit's window-local extents.
    pub surface_x: i32,
    pub surface_y: i32,
}

impl WindowPlace {
    /// A node's window-local `bounds` as a rectangle of the space's pointer.
    pub fn to_space(&self, bounds: crate::Rect) -> crate::Rect {
        crate::Rect { x: self.surface_x.saturating_add(bounds.x), y: self.surface_y.saturating_add(bounds.y), ..bounds }
    }

    /// The window's own rectangle in the space.
    pub fn area(&self) -> crate::Rect {
        crate::Rect { x: self.x, y: self.y, width: self.width, height: self.height }
    }

    /// This place with its origin at the toolkit's content when the window
    /// node's own `window` bounds are smaller than the window: Qt's
    /// client-side frame (a title bar on top, equal borders on the other
    /// sides) is outside the extents it reports (measured: 794x567 in an
    /// 800x600 window, the content at 3,30). GTK's extents count its own
    /// header bar and shadows: unchanged.
    pub fn content(&self, window: Option<crate::Rect>) -> WindowPlace {
        let mut place = self.clone();
        let Some(window) = window.filter(|w| w.width > 0 && w.height > 0 && w.width < self.width && w.height < self.height) else {
            return place;
        };
        let side = (self.width - window.width) / 2;
        let top = self.height - window.height - side;
        if (0..=32).contains(&side) && (side..=80).contains(&top) {
            place.surface_x += side;
            place.surface_y += top;
        }
        place
    }
}

/// Where the window named `name` of the app with `pid` sits in the space:
/// the window of that process with that title, else its only window.
/// `None` = no such window (or several and none by that title). Its place
/// plus a node's window-local [`Node::bounds`] is a point of the space's
/// pointer (Wayland toolkits report window-local extents, measured).
pub fn place<'a>(pid: Option<u32>, name: &str, windows: &'a [WindowPlace]) -> Option<&'a WindowPlace> {
    let pid = pid?;
    let own: Vec<&WindowPlace> = windows.iter().filter(|w| w.pid == Some(pid)).collect();
    own.iter().find(|w| w.title.as_deref() == Some(name)).copied().or_else(|| (own.len() == 1).then(|| own[0]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roles_read_as_accesskits_names() {
        assert_eq!(serde_json::to_value(Role::MenuItemCheckBox).unwrap(), "MenuItemCheckBox");
        assert_eq!(Role::MenuItemCheckBox.snake(), "menu_item_check_box");
        assert_eq!(Role::Button.snake(), "button");
        assert_eq!(serde_json::from_value::<Role>(serde_json::json!("PasswordInput")).unwrap(), Role::PasswordInput);
    }

    #[test]
    fn a_node_reference_is_one_string() {
        let node = NodeRef::new(":1.5", "/org/a11y/atspi/accessible/12");
        assert_eq!(serde_json::to_value(&node).unwrap(), ":1.5/org/a11y/atspi/accessible/12");
        assert_eq!(serde_json::from_value::<NodeRef>(serde_json::json!(":1.5/org/a11y/atspi/accessible/12")).unwrap(), node);
        assert!("no-path".parse::<NodeRef>().is_err());
    }

    #[test]
    fn the_guard_goes_by_pid_or_name_without_case() {
        let guard = Guard { identities: vec!["org.keepassxc.KeePassXC".into(), "keepassxc".into()], pids: vec![77], processes: None };
        assert!(guard.protects(Some(77), &[]));
        assert!(guard.protects(None, &["KeePassXC"]));
        assert!(guard.protects(Some(1), &["", "keepassxc"]));
        assert!(!guard.protects(Some(1), &["gedit", ""]));
    }

    /// #EDE-27 review: with the compositor's word on the desktop's
    /// processes, what it did not vouch for is protected (fails closed).
    #[test]
    fn the_guard_fails_closed_on_what_the_compositor_did_not_vouch_for() {
        let guard = Guard { processes: Some(vec![(10, false), (11, true)]), ..Guard::default() };
        assert!(!guard.protects(Some(10), &["gedit"]));
        assert!(guard.protects(Some(11), &["gedit"]), "classified protected");
        assert!(guard.protects(Some(12), &["gedit"]), "not the space's, or started since");
        assert!(guard.protects(None, &["gedit"]), "no readable pid");
    }

    #[test]
    fn app_numbers_never_overflow() {
        let huge = Rect { x: i32::MAX - 1, y: i32::MIN, width: i32::MAX, height: -5 };
        let _ = huge.center();
        let place = WindowPlace { pid: None, title: None, x: 0, y: 0, width: 10, height: 10, surface_x: i32::MAX, surface_y: 0 };
        assert_eq!(place.to_space(huge).x, i32::MAX);
        assert!(!place.area().contains(place.to_space(huge).center()));
    }

    #[test]
    fn a_window_is_placed_by_process_then_title() {
        let windows = [
            WindowPlace { pid: Some(5), title: Some("Main".into()), x: 10, y: 20, width: 300, height: 200, surface_x: 0, surface_y: 0 },
            WindowPlace { pid: Some(5), title: Some("Open".into()), x: 50, y: 60, width: 100, height: 100, surface_x: 40, surface_y: 50 },
            WindowPlace { pid: Some(6), title: None, x: 1, y: 2, width: 3, height: 4, surface_x: 1, surface_y: 2 },
        ];
        assert_eq!(place(Some(5), "Open", &windows).map(|w| (w.x, w.y)), Some((50, 60)));
        assert_eq!(place(Some(5), "Other", &windows), None, "two windows, neither by that name");
        assert_eq!(place(Some(6), "anything", &windows).map(|w| w.x), Some(1), "its only window");
        assert_eq!(place(None, "Main", &windows), None);
        let open = place(Some(5), "Open", &windows).unwrap();
        assert_eq!(open.to_space(crate::Rect { x: 3, y: 4, width: 20, height: 10 }), crate::Rect { x: 43, y: 54, width: 20, height: 10 }, "from the surface's origin");
        let qt = WindowPlace { pid: Some(7), title: None, x: 0, y: 0, width: 800, height: 600, surface_x: 0, surface_y: 0 };
        let inner = qt.content(Some(crate::Rect { x: 0, y: 0, width: 794, height: 567 }));
        assert_eq!((inner.surface_x, inner.surface_y), (3, 30), "inside a client-side frame");
        assert_eq!(qt.content(Some(crate::Rect { x: 0, y: 0, width: 800, height: 600 })), qt, "extents that count the frame");
        assert_eq!(qt.content(None), qt);
    }
}
