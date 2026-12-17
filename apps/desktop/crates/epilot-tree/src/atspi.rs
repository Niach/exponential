//! The AT-SPI backend: one desktop's accessibility bus (an eDE agent
//! space's), over raw zbus.
//!
//! **Speed.** A naive walk of a Qt window costs about 27,000 D-Bus calls
//! and 1.2 to 8 s (measured). Here every read is scoped (a node and a
//! depth, within [`Limits`]) and batched: a level of the tree is read at
//! once, every call of every node of it in flight together on one
//! connection, so a snapshot costs a few round trips per level, not one
//! per call. A node at the depth limit is counted (`ChildCount`), not read.
//!
//! **Toolkits** (measured on Mint, `docs/spec/app-wrappers.md` 4.1): GTK3
//! and GTK4 build a tree by themselves, Qt and Chromium only with
//! accessibility on at their start (eDE does that in every space). GTK4's
//! `Text.GetText(0, -1)` answers nothing: the character count is passed.
//! Chromium's `<input>` has no EditableText: `set_text` is `unsupported`
//! there and the caller types. Qt's selection says yes and often does not
//! follow; GTK4 drops a click under 300 ms after the last.
//!
//! **Protected apps**: eDE keeps them off a space's bus (no accessibility
//! bus at all while one runs there). [`Guard`] is the second layer: an app
//! whose process the compositor did not vouch for, or classified
//! protected, is listed by name and nothing of it is read or driven, also
//! when another app's tree points into it (a child, a parent, a table
//! cell of another app is checked like an app of its own). A process whose
//! pid cannot be read counts as protected.
//!
//! **Untrusted text** ([`crate::text`]): every string is cleaned and capped
//! on read, error texts included.
//!
//! **Leaner reads** (#EXP-2840; about 12 calls per node before, measured
//! on Element): a node's Accessible properties (name, description, id,
//! child count, parent) come in ONE `Properties.GetAll` where its app's
//! toolkit is one measured to answer it ([`BULK_TOOLKITS`]); a node whose
//! `ChildCount` is 0 is not asked for its children, a text whose
//! `CharacterCount` is 0 is not read, the parent is asked only of plain
//! containers that GetAll did not already place, and a caller asking for
//! less ([`Fields::CONTENT`]) gets no description, extents or action names
//! read. Elsewhere (Qt: a GetAll dropped a Qt 6.4 app off the bus,
//! measured, so it is never sent there), one `Get` per property as before. A GetAll that fails or leaves a property
//! out falls back to that property's `Get`; one that fails in any way (an
//! error, no answer in time: never counted as a hung app) turns GetAll
//! off for the app in that backend. [`READING_ENV`] turns it off for
//! every app. `Cache.GetItems` is not used:
//! see [`BULK_TOOLKITS`].
//!
//! **Time**: an app that does not answer within [`Limits::call_timeout`]
//! is left out of the rest of a snapshot ([`Snapshot::skipped`]); a
//! snapshot stops descending at [`Limits::deadline`].

use std::{
    collections::{BTreeMap, HashMap, HashSet},
    future::Future,
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};

use futures_util::future::{join_all, select, Either};
use zbus::{zvariant::OwnedObjectPath, zvariant::OwnedValue, Connection};

use crate::{
    text::{clean, MAX_STRING},
    ActOutcome, Action, AppInfo, Capability, Cell, EventKind, EventStream, Fields, Guard, Located, Node, NodeRef, Role, Scope, Snapshot, State, Table, TreeBackend, TreeError, TreeEvent, Value, WindowNode,
};

const REGISTRY: &str = "org.a11y.atspi.Registry";
const ROOT: &str = "/org/a11y/atspi/accessible/root";
const ACCESSIBLE: &str = "org.a11y.atspi.Accessible";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";
/// `ATSPI_COORD_TYPE_WINDOW`: extents relative to the node's window.
const COORD_WINDOW: u32 = 1;
/// `ATSPI_SCROLL_ANYWHERE`.
const SCROLL_ANYWHERE: u32 = 6;
/// AT-SPI's role numbers (`AtspiRole`) of what needs telling apart.
const ROLE_PASSWORD: u32 = 40;
const ROLE_APPLICATION: u32 = 75;
/// The `AtspiStateType` bits read here.
const STATE_DEFUNCT: u32 = 6;

/// The toolkits (`Application.ToolkitName`, compared without case) whose
/// apps answer `Properties.GetAll` on a node with the same values its
/// `Get`s give (measured on Mint, #EXP-2840): at-spi2-atk's bridge (`gtk`
/// for GTK3, `Chromium` for Chromium and Electron: Element 1.12.37, every
/// one of its 282 nodes the same; it hands the attributes too) and GTK4's
/// own (`GTK`). Never Qt: a GetAll sent to Qt 6.4's adaptor dropped the
/// app off the accessibility bus (measured: its connection went, the
/// process stayed). An app that claims one of these and then does not
/// answer GetAll falls back per property (and per app), so a false claim
/// costs calls, never correctness.
///
/// `Cache.GetItems` is not used: at-spi2-atk 2.52 (GTK3, Chromium) and
/// Qt 6.4 do not have it (measured: `UnknownMethod`, no cache); only GTK4
/// answers it (21 of 21 nodes), and nothing in its answer says it is whole
/// or current, so a check against the live tree would cost the calls it
/// saves.
pub const BULK_TOOLKITS: [&str; 2] = ["gtk", "Chromium"];

/// How a node's properties are read ([`AtspiBackend::with_reading`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Reading {
    /// `Properties.GetAll` where the app's toolkit is one of
    /// [`BULK_TOOLKITS`], one `Get` per property elsewhere.
    #[default]
    Bulk,
    /// One `Get` per property everywhere.
    PerCall,
}

/// The switch that turns GetAll off for every backend of the process,
/// whatever [`AtspiBackend::with_reading`] says: `EPILOT_TREE_READING=per-property`
/// (read when a backend connects). For a toolkit or version that turns
/// out to mind GetAll before a release can say so in [`BULK_TOOLKITS`].
pub const READING_ENV: &str = "EPILOT_TREE_READING";

impl Reading {
    /// Whether [`READING_ENV`]'s value `value` forces one `Get` per
    /// property (`per-property`, any case; anything else does not).
    pub fn forced(value: Option<&str>) -> bool {
        value.is_some_and(|v| v.trim().eq_ignore_ascii_case("per-property"))
    }
}

/// A node's Accessible properties as one read has them.
#[derive(Default)]
struct Props {
    name: String,
    description: String,
    id: Option<String>,
    /// `None` = not asked or not answered.
    child_count: Option<i32>,
    /// `Some` = GetAll placed it (`Some(None)`: no parent); `None` = not known.
    parent: Option<Option<(String, String)>>,
    /// The attributes, where GetAll hands them (at-spi2-atk does).
    attributes: Option<HashMap<String, String>>,
}

/// What one read may cost at most.
#[derive(Clone, Debug)]
pub struct Limits {
    /// Nodes in one snapshot.
    pub max_nodes: usize,
    /// Children read of one node (a list of thousands is counted, not read).
    pub max_children: usize,
    /// Characters of one node's text.
    pub max_text: usize,
    /// Rows of one table.
    pub max_rows: usize,
    /// Nodes in flight at once.
    pub batch: usize,
    /// How long one call may take before the app counts as not answering.
    pub call_timeout: Duration,
    /// How long one snapshot may take: past it, it stops descending.
    pub deadline: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Self { max_nodes: 2000, max_children: 400, max_text: 2000, max_rows: 500, batch: 64, call_timeout: Duration::from_secs(3), deadline: Duration::from_secs(10) }
    }
}

/// One accessibility bus.
pub struct AtspiBackend {
    conn: Connection,
    guard: Guard,
    limits: Limits,
    /// App (unique name) → `Some(its name)` when protected.
    protected: Mutex<HashMap<String, Option<String>>>,
    /// Apps (unique names) that did not answer in time: not asked again.
    hung: Mutex<HashSet<String>>,
    /// D-Bus calls sent so far ([`AtspiBackend::calls`]).
    calls: AtomicU64,
    reading: Reading,
    /// [`READING_ENV`] said `per-property`: no GetAll at all.
    forced: bool,
    /// App (unique name) → its toolkit's name, as read when it was first met.
    toolkits: Mutex<HashMap<String, String>>,
    /// Apps whose GetAll failed (an error, no answer in time, the method
    /// not there): asked per property from then on, by this backend.
    no_bulk: Mutex<HashSet<String>>,
}

fn unavailable(e: impl std::fmt::Display) -> TreeError {
    TreeError::Unavailable(e.to_string())
}

/// A D-Bus failure, as a tree's.
fn failed(e: zbus::Error) -> TreeError {
    match &e {
        zbus::Error::MethodError(name, text, _) => {
            let name = name.as_str();
            if name.ends_with(".UnknownObject") || name.ends_with(".ServiceUnknown") || name.ends_with(".NameHasNoOwner") || name.ends_with(".UnknownMethod") && text.as_deref().is_some_and(|t| t.contains("object")) {
                TreeError::Gone
            } else if name.ends_with(".NoReply") || name.ends_with(".Timeout") {
                TreeError::Timeout
            } else {
                TreeError::Toolkit(clean(&format!("{name}: {}", text.as_deref().unwrap_or("")), 200))
            }
        }
        zbus::Error::InputOutput(_) => TreeError::Unavailable(clean(&e.to_string(), 200)),
        _ => TreeError::Toolkit(clean(&e.to_string(), 200)),
    }
}

/// `future`, or [`TreeError::Timeout`] after `limit`.
async fn within<T>(limit: Duration, future: impl Future<Output = Result<T, TreeError>>) -> Result<T, TreeError> {
    let future = std::pin::pin!(future);
    match select(future, async_io::Timer::after(limit)).await {
        Either::Left((result, _)) => result,
        Either::Right(_) => Err(TreeError::Timeout),
    }
}

/// AT-SPI's role → AccessKit's. `states` decide a few (an editable text).
/// An app's top-level child: a window, whatever plain container role its
/// toolkit gives it (Qt's top-level widgets are fillers or panels).
fn top_level(role: Role) -> Role {
    if role.is_plain_container() {
        Role::Window
    } else {
        role
    }
}

pub fn role_of(role: u32, states: &[State]) -> Role {
    let editable = states.contains(&State::Editable);
    match role {
        1 | 29 | 116 | 122 => Role::Label,
        2 | 101 => Role::Alert,
        3 | 4 | 13 | 26 | 27 | 100 => Role::Image,
        5 => Role::Grid,
        6 | 18 => Role::Canvas,
        7 => Role::CheckBox,
        8 => Role::MenuItemCheckBox,
        9 => Role::ColorWell,
        10 | 57 => Role::ColumnHeader,
        11 | 76 => Role::ComboBox,
        12 => Role::DateInput,
        14 | 23 | 28 | 69 | 89 => Role::Window,
        15 | 51 => Role::Slider,
        16 | 19 | 22 => Role::Dialog,
        17 => Role::Directory,
        20 | 21 | 39 | 86 | 104 => Role::GenericContainer,
        24 | 30 | 36 | 46 => Role::Pane,
        25 | 82 | 84 | 92..=96 => Role::Document,
        31 => Role::List,
        32 => Role::ListItem,
        33 | 41 => Role::Menu,
        34 => Role::MenuBar,
        35 | 59 => Role::MenuItem,
        37 => Role::Tab,
        38 => Role::TabList,
        40 => Role::PasswordInput,
        42 => Role::ProgressIndicator,
        43 | 62 | 129 => Role::Button,
        44 => Role::RadioButton,
        45 => Role::MenuItemRadio,
        47 | 58 => Role::RowHeader,
        48 => Role::ScrollBar,
        49 | 68 => Role::ScrollView,
        50 => Role::Separator,
        52 => Role::SpinButton,
        53 => Role::Splitter,
        54 | 102 => Role::Status,
        55 => Role::Table,
        56 => Role::Cell,
        60 => Role::Terminal,
        61 | 77 | 79 if editable && states.contains(&State::Multiline) => Role::MultilineTextInput,
        61 | 77 | 79 if editable => Role::TextInput,
        77 | 79 => Role::TextInput,
        61 => Role::Label,
        63 => Role::Toolbar,
        64 => Role::Tooltip,
        65 => Role::Tree,
        66 => Role::TreeGrid,
        71 => Role::Header,
        72 => Role::Footer,
        73 => Role::Paragraph,
        75 => Role::Application,
        78 => Role::Embed,
        80 => Role::Figure,
        81 => Role::Caption,
        83 => Role::Heading,
        85 => Role::Section,
        87 => Role::Form,
        88 => Role::Link,
        90 => Role::Row,
        91 => Role::TreeItem,
        97 => Role::Comment,
        98 => Role::ListBox,
        99 => Role::Group,
        103 => Role::Meter,
        105 => Role::Blockquote,
        106 => Role::Audio,
        107 => Role::Video,
        108 | 123 => Role::Definition,
        109 => Role::Article,
        110 => Role::Region,
        111 => Role::Log,
        112 => Role::Marquee,
        113 | 117 | 118 => Role::Math,
        114 => Role::Slider,
        115 => Role::Timer,
        119 => Role::Subscript,
        120 => Role::Superscript,
        121 => Role::DescriptionList,
        124 => Role::Note,
        125 => Role::ContentDeletion,
        126 => Role::ContentInsertion,
        127 => Role::Mark,
        128 => Role::Suggestion,
        _ => Role::Unknown,
    }
}

/// AT-SPI's state set (two words of bits) → the neutral states.
pub fn states_of(bits: &[u32]) -> Vec<State> {
    let on = |bit: u32| bits.get((bit / 32) as usize).is_some_and(|word| word & (1 << (bit % 32)) != 0);
    let table: [(u32, State); 27] = [
        (1, State::Active),
        (3, State::Busy),
        (41, State::Checkable),
        (4, State::Checked),
        (5, State::Collapsed),
        (39, State::Default),
        (7, State::Editable),
        (8, State::Enabled),
        (24, State::Enabled),
        (9, State::Expandable),
        (10, State::Expanded),
        (11, State::Focusable),
        (12, State::Focused),
        (42, State::HasPopup),
        (36, State::Invalid),
        (32, State::Mixed),
        (16, State::Modal),
        (17, State::Multiline),
        (18, State::Multiselectable),
        (20, State::Pressed),
        (43, State::ReadOnly),
        (33, State::Required),
        (22, State::Selectable),
        (23, State::Selected),
        (25, State::Showing),
        (30, State::Visible),
        (40, State::Visited),
    ];
    let mut states: Vec<State> = table.iter().filter(|(bit, _)| on(*bit)).map(|(_, state)| *state).collect();
    states.dedup();
    states
}

/// One node as read, before its children are.
struct Read {
    node: Node,
    children: Vec<NodeRef>,
    /// Children were left unread by the child limit.
    capped: bool,
}

/// A connection to the first of `addresses` (D-Bus's `;`-separated list)
/// that answers; else what each said.
async fn first_of(addresses: &str) -> Result<zbus::Connection, String> {
    let mut said = Vec::new();
    for address in addresses.split(';').filter(|a| !a.trim().is_empty()) {
        let built = match zbus::connection::Builder::address(address) {
            Ok(builder) => within(Duration::from_secs(5), async { builder.build().await.map_err(|e| TreeError::Unavailable(e.to_string())) }).await,
            Err(e) => Err(TreeError::Unavailable(e.to_string())),
        };
        match built {
            Ok(conn) => return Ok(conn),
            Err(TreeError::Unavailable(e)) => said.push(format!("{address}: {e}")),
            Err(e) => said.push(format!("{address}: {e}")),
        }
    }
    Err(if said.is_empty() { "no address".to_string() } else { said.join("; ") })
}

impl AtspiBackend {
    /// The accessibility bus of the desktop whose session bus is
    /// `session_bus` (a space's `DBUS_SESSION_BUS_ADDRESS`):
    /// `org.a11y.Bus.GetAddress` there, then that bus.
    pub fn connect(session_bus: &str, guard: Guard) -> Result<Self, TreeError> {
        async_io::block_on(async {
            let session = first_of(session_bus).await.map_err(|e| unavailable(format!("the space's bus: {e}")))?;
            let reply = within(Duration::from_secs(10), async {
                session.call_method(Some("org.a11y.Bus"), "/org/a11y/bus", Some("org.a11y.Bus"), "GetAddress", &()).await.map_err(|e| unavailable(format!("no accessibility bus (AT-SPI): {e}")))
            })
            .await?;
            let address: String = reply.body().deserialize().map_err(unavailable)?;
            Self::open(&address, guard).await
        })
    }

    /// The accessibility bus at `address` itself.
    pub fn connect_a11y(address: &str, guard: Guard) -> Result<Self, TreeError> {
        async_io::block_on(Self::open(address, guard))
    }

    async fn open(address: &str, guard: Guard) -> Result<Self, TreeError> {
        let conn = first_of(address).await.map_err(|e| unavailable(format!("the accessibility bus: {e}")))?;
        Ok(Self {
            conn,
            guard,
            limits: Limits::default(),
            protected: Mutex::new(HashMap::new()),
            hung: Mutex::new(HashSet::new()),
            calls: AtomicU64::new(0),
            reading: Reading::default(),
            forced: Reading::forced(std::env::var(READING_ENV).ok().as_deref()),
            toolkits: Mutex::new(HashMap::new()),
            no_bulk: Mutex::new(HashSet::new()),
        })
    }

    pub fn with_limits(mut self, limits: Limits) -> Self {
        self.limits = limits;
        self
    }

    /// How node properties are read ([`Reading`]; `Bulk` by default).
    pub fn with_reading(mut self, reading: Reading) -> Self {
        self.reading = reading;
        self
    }

    /// Whether the app `app`'s node properties come by GetAll.
    fn bulk(&self, app: &str) -> bool {
        self.reading == Reading::Bulk
            && !self.forced
            && !self.no_bulk.lock().unwrap().contains(app)
            && self.toolkits.lock().unwrap().get(app).is_some_and(|t| BULK_TOOLKITS.iter().any(|b| b.eq_ignore_ascii_case(t)))
    }

    /// `iface`'s properties of `node` in one `GetAll`; `None` when it did
    /// not answer. Any failure (an error, no answer in time, a reply of
    /// the wrong shape) turns GetAll off for the app in this backend: it
    /// is asked per property from then on. A GetAll that does not answer
    /// in time does NOT count the app as hung: its `Get`s may well answer.
    async fn all(&self, node: &NodeRef, iface: &str) -> Option<HashMap<String, OwnedValue>> {
        match self.send::<_, HashMap<String, OwnedValue>>(node, PROPERTIES, "GetAll", &(iface,), false).await {
            Ok(all) => Some(all),
            Err(_) => {
                self.no_bulk.lock().unwrap().insert(node.app.clone());
                None
            }
        }
    }

    /// `node`'s Accessible properties: by GetAll (`bulk`), a missing or
    /// malformed one by its own `Get`; else one `Get` each. The child count
    /// is asked only when `count` (the node's children are not read).
    async fn accessible(&self, node: &NodeRef, bulk: bool, fields: Fields, count: bool) -> Props {
        if bulk {
            if let Some(mut all) = self.all(node, ACCESSIBLE).await {
                let take_string = |all: &mut HashMap<String, OwnedValue>, key: &str| all.remove(key).and_then(|v| String::try_from(v).ok()).map(|t| clean(&t, MAX_STRING));
                let name = take_string(&mut all, "Name");
                let description = if fields.description { take_string(&mut all, "Description") } else { Some(String::new()) };
                let id = take_string(&mut all, "AccessibleId");
                let child_count = all.remove("ChildCount").and_then(|v| i32::try_from(v).ok());
                let parent = all.remove("Parent").and_then(|v| OwnedValue::try_into(v).ok()).map(|(app, path): (String, OwnedObjectPath)| Some((app, path.as_str().to_string())));
                let attributes: Option<HashMap<String, String>> = all.remove("Attributes").and_then(|v| OwnedValue::try_into(v).ok());
                let (name, description, id, child_count) = futures_util::join!(
                    async { match name { Some(n) => n, None => self.string(node, ACCESSIBLE, "Name").await.unwrap_or_default() } },
                    async { match description { Some(d) => d, None => self.string(node, ACCESSIBLE, "Description").await.unwrap_or_default() } },
                    async { match id { Some(i) => Some(i), None => self.string(node, ACCESSIBLE, "AccessibleId").await.ok() } },
                    async { match child_count { Some(c) => Some(c), None if count => self.int(node, ACCESSIBLE, "ChildCount").await.ok(), None => None } },
                );
                return Props { name, description, id, child_count, parent, attributes };
            }
        }
        let (name, description, id, child_count) = futures_util::join!(
            self.string(node, ACCESSIBLE, "Name"),
            async { if fields.description { self.string(node, ACCESSIBLE, "Description").await.unwrap_or_default() } else { String::new() } },
            self.string(node, ACCESSIBLE, "AccessibleId"),
            async { if count { self.int(node, ACCESSIBLE, "ChildCount").await.ok() } else { None } },
        );
        Props { name: name.unwrap_or_default(), description, id: id.ok(), child_count, parent: None, attributes: None }
    }

    /// How many D-Bus calls this backend has sent (a cost measure: the
    /// difference around a read is what it cost).
    pub fn calls(&self) -> u64 {
        self.calls.load(Ordering::Relaxed)
    }

    async fn call<B, R>(&self, node: &NodeRef, iface: &str, method: &str, body: &B) -> Result<R, TreeError>
    where
        B: serde::Serialize + zbus::zvariant::DynamicType,
        R: for<'d> zbus::zvariant::DynamicDeserialize<'d>,
    {
        self.send(node, iface, method, body, true).await
    }

    /// One call; `hangs` = no answer in time counts the app as hung.
    async fn send<B, R>(&self, node: &NodeRef, iface: &str, method: &str, body: &B, hangs: bool) -> Result<R, TreeError>
    where
        B: serde::Serialize + zbus::zvariant::DynamicType,
        R: for<'d> zbus::zvariant::DynamicDeserialize<'d>,
    {
        if self.hung.lock().unwrap().contains(&node.app) {
            return Err(TreeError::Timeout);
        }
        self.calls.fetch_add(1, Ordering::Relaxed);
        let answer = within(self.limits.call_timeout, async {
            let reply = self.conn.call_method(Some(node.app.as_str()), node.path.as_str(), Some(iface), method, body).await.map_err(failed)?;
            reply.body().deserialize::<R>().map_err(|e| TreeError::Toolkit(clean(&format!("{iface}.{method}: {e}"), 200)))
        })
        .await;
        if hangs && matches!(answer, Err(TreeError::Timeout)) {
            self.hung.lock().unwrap().insert(node.app.clone());
        }
        answer
    }

    async fn property(&self, node: &NodeRef, iface: &str, name: &str) -> Result<OwnedValue, TreeError> {
        self.call(node, PROPERTIES, "Get", &(iface, name)).await
    }

    /// An app's string property, cleaned and capped ([`crate::text`]).
    async fn string(&self, node: &NodeRef, iface: &str, name: &str) -> Result<String, TreeError> {
        String::try_from(self.property(node, iface, name).await?).map(|text| clean(&text, MAX_STRING)).map_err(|e| TreeError::Toolkit(e.to_string()))
    }

    async fn int(&self, node: &NodeRef, iface: &str, name: &str) -> Result<i32, TreeError> {
        i32::try_from(self.property(node, iface, name).await?).map_err(|e| TreeError::Toolkit(e.to_string()))
    }

    async fn float(&self, node: &NodeRef, iface: &str, name: &str) -> Result<f64, TreeError> {
        f64::try_from(self.property(node, iface, name).await?).map_err(|e| TreeError::Toolkit(e.to_string()))
    }

    async fn children(&self, node: &NodeRef) -> Result<Vec<NodeRef>, TreeError> {
        let refs: Vec<(String, OwnedObjectPath)> = self.call(node, ACCESSIBLE, "GetChildren", &()).await?;
        Ok(refs.into_iter().filter(|(app, path)| !app.is_empty() && path.as_str() != "/org/a11y/atspi/null").map(|(app, path)| NodeRef::new(app, path.as_str())).collect())
    }

    async fn role_number(&self, node: &NodeRef) -> Result<u32, TreeError> {
        self.call(node, ACCESSIBLE, "GetRole", &()).await
    }

    async fn state_bits(&self, node: &NodeRef) -> Result<Vec<u32>, TreeError> {
        self.call(node, ACCESSIBLE, "GetState", &()).await
    }

    async fn interfaces(&self, node: &NodeRef) -> Result<Vec<String>, TreeError> {
        self.call(node, ACCESSIBLE, "GetInterfaces", &()).await
    }

    async fn action_names(&self, node: &NodeRef) -> Result<Vec<String>, TreeError> {
        let actions: Vec<(String, String, String)> = self.call(node, "org.a11y.atspi.Action", "GetActions", &()).await?;
        Ok(actions.into_iter().take(32).map(|(name, _, _)| clean(&name, 60)).collect())
    }

    async fn text(&self, node: &NodeRef) -> Result<String, TreeError> {
        let count = self.int(node, "org.a11y.atspi.Text", "CharacterCount").await?;
        // GTK4 answers '' to (0, -1): the count is passed (measured).
        let end = count.clamp(0, self.limits.max_text as i32);
        // No characters: nothing to read (#EXP-2840).
        if end == 0 {
            return Ok(String::new());
        }
        let text: String = self.call(node, "org.a11y.atspi.Text", "GetText", &(0i32, end)).await?;
        Ok(clean(&text, self.limits.max_text))
    }

    async fn value(&self, node: &NodeRef, bulk: bool) -> Result<Value, TreeError> {
        const VALUE: &str = "org.a11y.atspi.Value";
        // Asked again: a GetAll that failed earlier in this read (the
        // node's own Accessible one) has turned it off for the app.
        if bulk && self.bulk(&node.app) {
            if let Some(mut all) = self.all(node, VALUE).await {
                let mut number = |key: &str| all.remove(key).and_then(|v| f64::try_from(v).ok());
                if let Some(current) = number("CurrentValue") {
                    let (min, max) = (number("MinimumValue"), number("MaximumValue"));
                    let text = all.remove("Text").and_then(|v| String::try_from(v).ok()).map(|t| clean(&t, MAX_STRING)).filter(|t| !t.is_empty());
                    return Ok(Value { current, min, max, text });
                }
            }
        }
        let (current, min, max, text) = futures_util::join!(self.float(node, VALUE, "CurrentValue"), self.float(node, VALUE, "MinimumValue"), self.float(node, VALUE, "MaximumValue"), self.string(node, VALUE, "Text"));
        Ok(Value { current: current?, min: min.ok(), max: max.ok(), text: text.ok().filter(|t| !t.is_empty()) })
    }

    /// The process behind an app's unique name on the bus.
    async fn pid_of(&self, app: &str) -> Option<u32> {
        self.calls.fetch_add(1, Ordering::Relaxed);
        let reply = within(self.limits.call_timeout, async {
            self.conn.call_method(Some("org.freedesktop.DBus"), "/org/freedesktop/DBus", Some("org.freedesktop.DBus"), "GetConnectionUnixProcessID", &(app,)).await.map_err(failed)
        })
        .await
        .ok()?;
        reply.body().deserialize::<u32>().ok()
    }

    /// `Some(its name)` when the app `app` (a unique name) is protected;
    /// asked once per app and backend. Fails closed: a pid that cannot be
    /// read is no process the compositor vouched for ([`Guard`]).
    async fn protected_app(&self, app: &str) -> Option<String> {
        if let Some(known) = self.protected.lock().unwrap().get(app) {
            return known.clone();
        }
        let root = NodeRef::new(app, ROOT);
        let (pid, name, toolkit) = futures_util::join!(self.pid_of(app), self.string(&root, ACCESSIBLE, "Name"), self.string(&root, "org.a11y.atspi.Application", "ToolkitName"));
        let name = name.unwrap_or_default();
        let exe = pid.and_then(|pid| std::fs::read_link(format!("/proc/{pid}/exe")).ok()).and_then(|exe| exe.file_name().map(|n| n.to_string_lossy().into_owned())).unwrap_or_default();
        let comm = pid.and_then(|pid| std::fs::read_to_string(format!("/proc/{pid}/comm")).ok()).map(|c| c.trim().to_string()).unwrap_or_default();
        self.toolkits.lock().unwrap().insert(app.to_string(), toolkit.unwrap_or_default());
        let protected = self.guard.protects(pid, &[name.as_str(), exe.as_str(), comm.as_str()]).then(|| clean(if name.is_empty() { if exe.is_empty() { app } else { &exe } } else { &name }, 80));
        self.protected.lock().unwrap().insert(app.to_string(), protected.clone());
        protected
    }

    /// [`TreeError::Protected`] for a protected app's node.
    async fn allowed(&self, node: &NodeRef) -> Result<(), TreeError> {
        match self.protected_app(&node.app).await {
            Some(app) => Err(TreeError::Protected { app }),
            None => Ok(()),
        }
    }

    /// One node, everything but its children; `children` = read their
    /// references too (else they are counted). `fields` = what besides the
    /// content is read ([`Fields`]).
    async fn read(&self, node: &NodeRef, children: bool, fields: Fields) -> Result<Read, TreeError> {
        let bulk = self.bulk(&node.app);
        let (mut props, role, bits, interfaces, asked, listed) = futures_util::join!(
            self.accessible(node, bulk, fields, !children),
            self.role_number(node),
            self.state_bits(node),
            self.interfaces(node),
            async {
                // By GetAll they may come with the properties (at-spi2-atk).
                if bulk {
                    None
                } else {
                    Some(self.call::<_, HashMap<String, String>>(node, ACCESSIBLE, "GetAttributes", &()).await)
                }
            },
            async {
                // By GetAll the count comes first: a node with none is not asked.
                if children && !bulk {
                    Some(self.children(node).await)
                } else {
                    None
                }
            },
        );
        let role_number = role?;
        let bits = bits.unwrap_or_default();
        if bits.get(0).is_some_and(|word| word & (1 << STATE_DEFUNCT) != 0) {
            return Err(TreeError::Gone);
        }
        let states = states_of(&bits);
        let interfaces = interfaces.unwrap_or_default();
        let has = |iface: &str| interfaces.iter().any(|i| i == iface);
        let password = role_number == ROLE_PASSWORD;
        let role = role_of(role_number, &states);
        let given = props.attributes.take();
        let (attributes, kids, extents, text, value, actions, top) = futures_util::join!(
            async {
                match (asked, given) {
                    (Some(asked), _) => asked,
                    (None, Some(given)) => Ok(given),
                    (None, None) => self.call::<_, HashMap<String, String>>(node, ACCESSIBLE, "GetAttributes", &()).await,
                }
            },
            async {
                match listed {
                    Some(listed) => listed,
                    None if !children => Ok(Vec::new()),
                    // The app says it has no children: there are none to list.
                    None if props.child_count == Some(0) => Ok(Vec::new()),
                    None => self.children(node).await,
                }
            },
            async {
                if fields.bounds && has("org.a11y.atspi.Component") && role_number != ROLE_APPLICATION {
                    self.call::<_, (i32, i32, i32, i32)>(node, "org.a11y.atspi.Component", "GetExtents", &(COORD_WINDOW,)).await.ok()
                } else {
                    None
                }
            },
            async {
                // A password field's text is never read.
                if has("org.a11y.atspi.Text") && !password {
                    self.text(node).await.ok()
                } else {
                    None
                }
            },
            async {
                if has("org.a11y.atspi.Value") && !password {
                    self.value(node, bulk).await.ok()
                } else {
                    None
                }
            },
            async {
                if fields.actions && has("org.a11y.atspi.Action") {
                    self.action_names(node).await.unwrap_or_default()
                } else {
                    Vec::new()
                }
            },
            async {
                // A container right below its app is a window (Qt's are
                // fillers or panels): only those few are asked, unless
                // GetAll already said where they are.
                if role.is_plain_container() {
                    match &props.parent {
                        Some(parent) => parent.as_ref().is_some_and(|(_, path)| path == ROOT),
                        None => {
                            let parent: Option<(String, OwnedObjectPath)> = self.property(node, ACCESSIBLE, "Parent").await.ok().and_then(|p| OwnedValue::try_into(p).ok());
                            parent.is_some_and(|(_, path)| path.as_str() == ROOT)
                        }
                    }
                } else {
                    false
                }
            },
        );
        let attributes: BTreeMap<String, String> = attributes.unwrap_or_default().into_iter().take(32).map(|(k, v)| (clean(&k, 60), clean(&v, 200))).collect();
        let id = attributes.get("id").cloned().filter(|id| !id.is_empty()).or_else(|| props.id.clone().filter(|id| !id.is_empty())).map(|id| clean(&id, 120));
        let mut supports = Vec::new();
        for (iface, capability) in [("org.a11y.atspi.EditableText", Capability::Text), ("org.a11y.atspi.Selection", Capability::Selection), ("org.a11y.atspi.Table", Capability::Table), ("org.a11y.atspi.Value", Capability::Value), ("org.a11y.atspi.Component", Capability::Component)] {
            if has(iface) {
                supports.push(capability);
            }
        }
        let mut kids = kids?;
        // Not read here: counted. A count that did not come is one child
        // at least, so a reader reads the node again rather than taking it
        // for a leaf.
        let mut unread = if children { 0 } else { props.child_count.map_or(1, |c| c.max(0) as usize) };
        let capped = kids.len() > self.limits.max_children;
        if capped {
            unread += kids.len() - self.limits.max_children;
            kids.truncate(self.limits.max_children);
        }
        let node = Node {
            node: node.clone(),
            role: if top { top_level(role) } else { role },
            name: props.name,
            description: props.description,
            id,
            states,
            // An entry's empty text says something; a label's is its name.
            text: text.filter(|t| !t.is_empty() || has("org.a11y.atspi.EditableText")),
            value,
            actions,
            attributes,
            bounds: extents.map(|(x, y, width, height)| crate::Rect { x, y, width, height }),
            supports,
            protected: false,
            unread_children: (unread > 0).then_some(unread as u32),
            children: Vec::new(),
        };
        Ok(Read { node, children: kids, capped })
    }

    /// `roots` and what is under them, level by level, every node of a
    /// level in flight together (in batches of [`Limits::batch`]). A node
    /// of another app than its parent's (an app root on the desktop, or a
    /// reference one app hands out into another) is checked like an app of
    /// its own: a protected one is listed by name, never read. An app that
    /// does not answer is left out; past [`Limits::deadline`] the walk
    /// stops descending.
    async fn walk(&self, root: &NodeRef, max_depth: u32, fields: Fields) -> Result<Snapshot, TreeError> {
        let started = Instant::now();
        // The arena: each node, its parent's slot.
        let mut nodes: Vec<(Node, Option<usize>)> = Vec::new();
        let mut truncated = false;
        let mut skipped: Vec<String> = Vec::new();
        let mut level: Vec<(NodeRef, Option<usize>)> = vec![(root.clone(), None)];
        let mut depth = 0u32;
        while !level.is_empty() {
            if started.elapsed() > self.limits.deadline {
                truncated = true;
                for (_, parent) in &level {
                    if let Some(parent) = parent {
                        let node = &mut nodes[*parent].0;
                        node.unread_children = Some(node.unread_children.unwrap_or(0) + 1);
                    }
                }
                break;
            }
            let deeper = depth < max_depth;
            let mut next = Vec::new();
            for batch in level.chunks(self.limits.batch.max(1)) {
                let parent_apps: Vec<Option<String>> = batch.iter().map(|(_, parent)| parent.map(|p| nodes[p].0.node.app.clone())).collect();
                let reads = join_all(batch.iter().zip(parent_apps).map(|((node, parent), parent_app)| async move {
                    // Another app's node: allowed only as an app of its own.
                    if parent_app.is_some_and(|app| app != node.app) {
                        if let Some(name) = self.protected_app(&node.app).await {
                            let protected = Node { node: node.clone(), role: Role::Application, name, protected: true, ..Node::default() };
                            return (Ok(Read { node: protected, children: Vec::new(), capped: false }), *parent);
                        }
                    }
                    (self.read(node, deeper, fields).await, *parent)
                }))
                .await;
                for ((node_ref, _), (read, parent)) in batch.iter().zip(reads) {
                    let read = match read {
                        Ok(read) => read,
                        // A node that went while the level was read, or that
                        // its toolkit cannot answer for, is left out; the
                        // root's failing is the answer.
                        // It is marked on its parent as an unread child:
                        // a reader must not take the rest for the whole.
                        Err(TreeError::Gone | TreeError::Toolkit(_) | TreeError::Unsupported { .. }) if parent.is_some() => {
                            if let Some(p) = parent {
                                let node = &mut nodes[p].0;
                                node.unread_children = Some(node.unread_children.unwrap_or(0) + 1);
                            }
                            continue;
                        }
                        // An app that does not answer: left out, the rest read.
                        Err(TreeError::Timeout) if parent.is_some() => {
                            if !skipped.contains(&node_ref.app) {
                                skipped.push(node_ref.app.clone());
                            }
                            continue;
                        }
                        Err(e) => return Err(e),
                    };
                    let slot = nodes.len();
                    truncated |= read.capped;
                    let mut node = read.node;
                    let room = self.limits.max_nodes.saturating_sub(nodes.len() + 1 + next.len());
                    if read.children.len() > room {
                        truncated = true;
                        node.unread_children = Some(node.unread_children.unwrap_or(0) + (read.children.len() - room) as u32);
                    }
                    next.extend(read.children.into_iter().take(room).map(|child| (child, Some(slot))));
                    nodes.push((node, parent));
                }
            }
            level = next;
            depth += 1;
        }
        // Children into their parents, the deepest first.
        let mut built: Vec<Option<Node>> = Vec::with_capacity(nodes.len());
        let parents: Vec<Option<usize>> = nodes.iter().map(|(_, parent)| *parent).collect();
        built.extend(nodes.into_iter().map(|(node, _)| Some(node)));
        for slot in (1..built.len()).rev() {
            if let (Some(parent), Some(node)) = (parents[slot], built[slot].take()) {
                if let Some(parent) = built[parent].as_mut() {
                    parent.children.insert(0, node);
                }
            }
        }
        let root = built.into_iter().next().flatten().ok_or(TreeError::Gone)?;
        let mut snapshot = Snapshot::new(root, truncated);
        snapshot.skipped = skipped;
        Ok(snapshot)
    }

    /// The node's role, states and interfaces, the node checked to be there and allowed.
    async fn resolve(&self, node: &NodeRef) -> Result<(u32, Vec<State>, Vec<String>), TreeError> {
        self.allowed(node).await?;
        let (role, bits, interfaces) = futures_util::join!(self.role_number(node), self.state_bits(node), self.interfaces(node));
        let bits = bits?;
        if bits.get(0).is_some_and(|word| word & (1 << STATE_DEFUNCT) != 0) {
            return Err(TreeError::Gone);
        }
        Ok((role?, states_of(&bits), interfaces?))
    }

    async fn do_action(&self, node: &NodeRef, role: Role, wanted: &[&str], action: &Action) -> Result<ActOutcome, TreeError> {
        let names = self.action_names(node).await.unwrap_or_default();
        let lower: Vec<String> = names.iter().map(|n| n.to_lowercase()).collect();
        let index = wanted.iter().find_map(|want| lower.iter().position(|name| name == want)).or_else(|| wanted.iter().find_map(|want| lower.iter().position(|name| name.contains(want))));
        // A node with one action does that one when pressed.
        let index = index.or_else(|| (*action == Action::Press && names.len() == 1).then_some(0));
        let Some(index) = index else { return Err(TreeError::Unsupported { action: action.name().to_string(), role }) };
        let accepted: bool = self.call(node, "org.a11y.atspi.Action", "DoAction", &(index as i32,)).await?;
        Ok(ActOutcome { accepted, via: format!("Action.DoAction({})", names[index]) })
    }

    async fn act_async(&self, node: &NodeRef, action: &Action) -> Result<ActOutcome, TreeError> {
        let (role_number, states, interfaces) = self.resolve(node).await?;
        let role = role_of(role_number, &states);
        // A toolkit that lists an interface but does not implement the
        // method (GTK4's Component.GrabFocus) cannot do it: said so.
        self.act_on(node, action, role, &states, &interfaces).await.map_err(|e| match e {
            TreeError::Toolkit(why) if why.contains(".NotSupported") || why.contains(".NotImplemented") => TreeError::Unsupported { action: action.name().to_string(), role },
            e => e,
        })
    }

    async fn act_on(&self, node: &NodeRef, action: &Action, role: Role, states: &[State], interfaces: &[String]) -> Result<ActOutcome, TreeError> {
        let has = |iface: &str| interfaces.iter().any(|i| i == iface);
        let unsupported = || TreeError::Unsupported { action: action.name().to_string(), role };
        match action {
            Action::Press => self.do_action(node, role, &["click", "press", "activate", "jump", "toggle", "open", "invoke"], action).await,
            Action::SetText { text } => {
                if !has("org.a11y.atspi.EditableText") {
                    return Err(unsupported());
                }
                let accepted: bool = self.call(node, "org.a11y.atspi.EditableText", "SetTextContents", &(text.as_str(),)).await?;
                Ok(ActOutcome { accepted, via: "EditableText.SetTextContents".into() })
            }
            Action::Select => {
                // The parent selects among its children.
                let parent: (String, OwnedObjectPath) = OwnedValue::try_into(self.property(node, ACCESSIBLE, "Parent").await?).map_err(|e: zbus::zvariant::Error| TreeError::Toolkit(e.to_string()))?;
                let parent = NodeRef::new(parent.0, parent.1.as_str());
                // Another app's parent is checked like an app of its own.
                self.allowed(&parent).await?;
                let parent_interfaces = self.interfaces(&parent).await.unwrap_or_default();
                if parent_interfaces.iter().any(|i| i == "org.a11y.atspi.Selection") {
                    let index: i32 = self.call(node, ACCESSIBLE, "GetIndexInParent", &()).await?;
                    let accepted: bool = self.call(&parent, "org.a11y.atspi.Selection", "SelectChild", &(index,)).await?;
                    return Ok(ActOutcome { accepted, via: "Selection.SelectChild".into() });
                }
                if has("org.a11y.atspi.Action") {
                    return self.do_action(node, role, &["select", "activate", "click"], action).await;
                }
                Err(unsupported())
            }
            Action::Expand | Action::Collapse => {
                let expand = *action == Action::Expand;
                if states.contains(&State::Expanded) == expand && (states.contains(&State::Expandable) || states.contains(&State::Expanded)) {
                    return Ok(ActOutcome { accepted: true, via: format!("none: already {}", if expand { "expanded" } else { "collapsed" }) });
                }
                let wanted: &[&str] = if expand { &["expand or contract", "expand", "toggle", "activate", "showmenu", "press"] } else { &["expand or contract", "collapse", "toggle", "activate", "press"] };
                self.do_action(node, role, wanted, action).await
            }
            Action::Focus => {
                if !has("org.a11y.atspi.Component") {
                    return Err(unsupported());
                }
                let accepted: bool = self.call(node, "org.a11y.atspi.Component", "GrabFocus", &()).await?;
                Ok(ActOutcome { accepted, via: "Component.GrabFocus".into() })
            }
            Action::ScrollIntoView => {
                if !has("org.a11y.atspi.Component") {
                    return Err(unsupported());
                }
                let accepted: bool = self.call(node, "org.a11y.atspi.Component", "ScrollTo", &(SCROLL_ANYWHERE,)).await?;
                Ok(ActOutcome { accepted, via: "Component.ScrollTo".into() })
            }
        }
    }

    async fn label_of(&self, node: &NodeRef) -> String {
        let name = self.string(node, ACCESSIBLE, "Name").await.unwrap_or_default();
        if !name.is_empty() {
            return name;
        }
        let interfaces = self.interfaces(node).await.unwrap_or_default();
        if interfaces.iter().any(|i| i == "org.a11y.atspi.Text") && self.role_number(node).await.ok() != Some(ROLE_PASSWORD) {
            return self.text(node).await.unwrap_or_default();
        }
        String::new()
    }

    async fn table_async(&self, node: &NodeRef) -> Result<Table, TreeError> {
        const TABLE: &str = "org.a11y.atspi.Table";
        let (role_number, states, interfaces) = self.resolve(node).await?;
        if !interfaces.iter().any(|i| i == TABLE) {
            return Err(TreeError::Unsupported { action: "read a table".into(), role: role_of(role_number, &states) });
        }
        let (rows, columns) = futures_util::join!(self.int(node, TABLE, "NRows"), self.int(node, TABLE, "NColumns"));
        let (rows, columns) = (rows?.max(0) as usize, columns?.max(0) as usize);
        let headers = join_all((0..columns).map(|c| async move {
            match self.call::<_, (String, OwnedObjectPath)>(node, TABLE, "GetColumnHeader", &(c as i32,)).await {
                Ok((app, path)) if !app.is_empty() && path.as_str() != "/org/a11y/atspi/null" => {
                    let header = NodeRef::new(app, path.as_str());
                    match self.allowed(&header).await {
                        Ok(()) => self.label_of(&header).await,
                        Err(_) => String::new(),
                    }
                }
                _ => self.call::<_, String>(node, TABLE, "GetColumnDescription", &(c as i32,)).await.unwrap_or_default(),
            }
        }))
        .await;
        let read = rows.min(self.limits.max_rows);
        let mut out = Vec::with_capacity(read);
        for chunk in (0..read).collect::<Vec<_>>().chunks(self.limits.batch.max(1)) {
            let batch = join_all(chunk.iter().map(|&r| async move {
                join_all((0..columns).map(|c| async move {
                    let (app, path): (String, OwnedObjectPath) = self.call(node, TABLE, "GetAccessibleAt", &(r as i32, c as i32)).await?;
                    let cell = NodeRef::new(app, path.as_str());
                    // A cell of another app: checked like an app of its own.
                    if cell.app != node.app {
                        self.allowed(&cell).await?;
                    }
                    Ok::<Cell, TreeError>(Cell { text: self.label_of(&cell).await, node: cell })
                }))
                .await
                .into_iter()
                .collect::<Result<Vec<Cell>, TreeError>>()
            }))
            .await;
            for row in batch {
                out.push(row?);
            }
        }
        Ok(Table { columns: headers, rows: out, row_count: rows, truncated: read < rows })
    }

    async fn apps_async(&self) -> Result<Vec<AppInfo>, TreeError> {
        let registry = NodeRef::new(REGISTRY, ROOT);
        let roots = self.children(&registry).await.map_err(|e| match e {
            TreeError::Gone => TreeError::Unavailable("no AT-SPI registry on the bus".into()),
            e => e,
        })?;
        let apps = join_all(roots.into_iter().map(|root| async move {
            let protected = self.protected_app(&root.app).await;
            let (name, toolkit, pid) = futures_util::join!(self.string(&root, ACCESSIBLE, "Name"), self.string(&root, "org.a11y.atspi.Application", "ToolkitName"), self.pid_of(&root.app));
            let windows = if protected.is_some() {
                Vec::new()
            } else {
                let children = self.children(&root).await.unwrap_or_default();
                join_all(children.into_iter().map(|window| async move {
                    let (role, bits, name) = futures_util::join!(self.role_number(&window), self.state_bits(&window), self.string(&window, ACCESSIBLE, "Name"));
                    let states = states_of(&bits.unwrap_or_default());
                    // A top-level whose role does not answer is kept as
                    // Unknown: a reader judges it rather than never seeing it.
                    let role = role.map(|r| top_level(role_of(r, &states))).unwrap_or(Role::Unknown);
                    Some(WindowNode { role, name: name.unwrap_or_default(), states, node: window })
                }))
                .await
                .into_iter()
                .flatten()
                .collect()
            };
            AppInfo { node: root, name: protected.clone().unwrap_or_else(|| name.unwrap_or_default()), pid, toolkit: toolkit.ok().filter(|t| !t.is_empty()), protected: protected.is_some(), windows }
        }))
        .await;
        Ok(apps)
    }

    async fn focus_async(&self) -> Result<Option<NodeRef>, TreeError> {
        let apps = self.apps_async().await?;
        let active = apps.iter().filter(|a| !a.protected).flat_map(|a| a.windows.iter()).find(|w| w.states.contains(&State::Active));
        let Some(window) = active else { return Ok(None) };
        if window.states.contains(&State::Focused) {
            return Ok(Some(window.node.clone()));
        }
        // States and children only, level by level.
        let mut level = vec![window.node.clone()];
        let mut seen = 0;
        while !level.is_empty() && seen < self.limits.max_nodes {
            seen += level.len();
            let reads = join_all(level.iter().map(|node| async move {
                // Another app's node (a reference handed across): only an allowed one.
                if node.app != window.node.app && self.allowed(node).await.is_err() {
                    return (node.clone(), Ok(Vec::new()), Ok(Vec::new()));
                }
                (node.clone(), self.state_bits(node).await, self.children(node).await)
            }))
            .await;
            let mut next = Vec::new();
            for (node, bits, children) in reads {
                if states_of(&bits.unwrap_or_default()).contains(&State::Focused) {
                    return Ok(Some(node));
                }
                next.extend(children.unwrap_or_default().into_iter().take(self.limits.max_children));
            }
            level = next;
        }
        Ok(None)
    }

    async fn register_events(&self) {
        let registry = NodeRef::new(REGISTRY, "/org/a11y/atspi/registry");
        for event in ["object:children-changed", "object:text-changed", "object:state-changed", "window:create", "window:activate"] {
            let three: Result<(), TreeError> = self.call(&registry, "org.a11y.atspi.Registry", "RegisterEvent", &(event, Vec::<String>::new(), "")).await;
            if three.is_err() {
                let _: Result<(), TreeError> = self.call(&registry, "org.a11y.atspi.Registry", "RegisterEvent", &(event,)).await;
            }
        }
    }
}

/// One AT-SPI event signal → a [`TreeEvent`].
fn event_of(message: &zbus::Message) -> Option<TreeEvent> {
    let header = message.header();
    let (iface, member) = (header.interface()?.as_str().to_string(), header.member()?.as_str().to_string());
    let kind = match (iface.as_str(), member.as_str()) {
        ("org.a11y.atspi.Event.Object", "ChildrenChanged") => EventKind::ChildrenChanged,
        ("org.a11y.atspi.Event.Object", "TextChanged") => EventKind::TextChanged,
        ("org.a11y.atspi.Event.Object", "StateChanged") => EventKind::StateChanged,
        ("org.a11y.atspi.Event.Window", "Create") => EventKind::WindowCreated,
        ("org.a11y.atspi.Event.Window", "Activate") => EventKind::WindowActivated,
        _ => return None,
    };
    let node = NodeRef::new(header.sender()?.as_str(), header.path()?.as_str());
    let body = message.body();
    let (detail, value) = body
        .deserialize::<(String, i32, i32, OwnedValue, HashMap<String, OwnedValue>)>()
        .map(|(d, v, _, _, _)| (d, v))
        .or_else(|_| body.deserialize::<(String, i32, i32, OwnedValue, (String, OwnedObjectPath))>().map(|(d, v, _, _, _)| (d, v)))
        .unwrap_or_default();
    Some(TreeEvent { kind, node, detail, value })
}

impl TreeBackend for AtspiBackend {
    fn apps(&self) -> Result<Vec<AppInfo>, TreeError> {
        async_io::block_on(self.apps_async())
    }

    fn snapshot(&self, scope: &Scope, max_depth: u32) -> Result<Snapshot, TreeError> {
        self.snapshot_fields(scope, max_depth, Fields::ALL)
    }

    fn snapshot_fields(&self, scope: &Scope, max_depth: u32, fields: Fields) -> Result<Snapshot, TreeError> {
        async_io::block_on(async {
            match scope {
                Scope::Desktop => {
                    let mut snapshot = self.walk(&NodeRef::new(REGISTRY, ROOT), max_depth, fields).await?;
                    snapshot.root.role = Role::GenericContainer;
                    snapshot.root.name = "desktop".into();
                    Ok(snapshot)
                }
                Scope::App(node) | Scope::Node(node) => {
                    self.allowed(node).await?;
                    self.walk(node, max_depth, fields).await
                }
            }
        })
    }

    fn act(&self, node: &NodeRef, action: &Action) -> Result<ActOutcome, TreeError> {
        async_io::block_on(self.act_async(node, action))
    }

    fn table(&self, node: &NodeRef) -> Result<Table, TreeError> {
        async_io::block_on(self.table_async(node))
    }

    fn focus(&self) -> Result<Option<NodeRef>, TreeError> {
        async_io::block_on(self.focus_async())
    }

    fn locate(&self, node: &NodeRef) -> Result<Located, TreeError> {
        async_io::block_on(async {
            let (role_number, states, _) = self.resolve(node).await?;
            let (name, parent, index) = futures_util::join!(
                self.string(node, ACCESSIBLE, "Name"),
                async { self.property(node, ACCESSIBLE, "Parent").await.ok().and_then(|p| OwnedValue::try_into(p).ok()).map(|(app, path): (String, OwnedObjectPath)| NodeRef::new(app, path.as_str())) },
                self.call::<_, i32>(node, ACCESSIBLE, "GetIndexInParent", &()),
            );
            let role = role_of(role_number, &states);
            // As a read names it: a container right below its app is a window.
            let role = if parent.as_ref().is_some_and(|p| p.path == ROOT) { top_level(role) } else { role };
            Ok(Located { role, name: name.unwrap_or_default(), parent, index: index.ok().and_then(|i| u32::try_from(i).ok()) })
        })
    }

    fn events(&self, app: &NodeRef) -> Result<EventStream, TreeError> {
        async_io::block_on(self.allowed(app))?;
        // One rule: the app's signals; what is no event of ours is dropped.
        let rule = zbus::MatchRule::builder().msg_type(zbus::message::Type::Signal).sender(app.app.as_str()).map_err(|e| TreeError::Invalid(e.to_string()))?.build();
        let stream = async_io::block_on(async {
            self.register_events().await;
            zbus::MessageStream::for_match_rule(rule, &self.conn, Some(256)).await.map_err(failed)
        })?;
        let (sender, receiver) = std::sync::mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        std::thread::Builder::new()
            .name("epilot-tree events".into())
            .spawn(move || {
                use futures_util::StreamExt;
                let mut stream = std::pin::pin!(stream);
                async_io::block_on(async {
                    while !stopped.load(std::sync::atomic::Ordering::SeqCst) {
                        let next = std::pin::pin!(stream.next());
                        match select(next, async_io::Timer::after(Duration::from_millis(200))).await {
                            Either::Left((Some(Ok(message)), _)) => {
                                if let Some(event) = event_of(&message) {
                                    if sender.send(event).is_err() {
                                        return;
                                    }
                                }
                            }
                            Either::Left((None, _)) => return,
                            Either::Left((Some(Err(_)), _)) | Either::Right(_) => {}
                        }
                    }
                });
            })
            .map_err(|e| TreeError::Unavailable(e.to_string()))?;
        Ok(EventStream::new(receiver, stop))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_switch_forces_one_get_per_property() {
        assert!(Reading::forced(Some("per-property")));
        assert!(Reading::forced(Some(" Per-Property\n")));
        for other in [None, Some(""), Some("bulk"), Some("1"), Some("per property")] {
            assert!(!Reading::forced(other), "{other:?}");
        }
    }

    #[test]
    fn atspi_roles_map_onto_accesskits() {
        assert_eq!(role_of(43, &[]), Role::Button);
        assert_eq!(role_of(40, &[]), Role::PasswordInput);
        assert_eq!(role_of(79, &[State::Editable]), Role::TextInput);
        assert_eq!(role_of(61, &[State::Editable, State::Multiline]), Role::MultilineTextInput);
        assert_eq!(role_of(61, &[]), Role::Label, "a non-editable text is a label");
        assert_eq!(role_of(23, &[]), Role::Window);
        assert_eq!(role_of(16, &[]), Role::Dialog);
        assert_eq!(role_of(90, &[]), Role::Row);
        assert_eq!(role_of(75, &[]), Role::Application);
        assert_eq!(role_of(9999, &[]), Role::Unknown);
        // Every AT-SPI role up to 129 has a mapping or is Unknown on purpose.
        let unknown: Vec<u32> = (0..130).filter(|r| role_of(*r, &[]) == Role::Unknown).collect();
        assert_eq!(unknown, [0, 67, 70, 74], "Invalid, Unknown, Extended, Ruler");
    }

    #[test]
    fn atspi_state_bits_read_as_states() {
        // focused (12), enabled (8), sensitive (24), showing (25), visible (30); checkable (41) in the second word.
        let bits = [(1 << 12) | (1 << 8) | (1 << 24) | (1 << 25) | (1 << 30), 1 << (41 - 32)];
        assert_eq!(states_of(&bits), [State::Checkable, State::Enabled, State::Focused, State::Showing, State::Visible]);
        assert_eq!(states_of(&[]), []);
    }
}
