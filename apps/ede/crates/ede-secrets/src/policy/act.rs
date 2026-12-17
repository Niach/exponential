//! Provider actions (#EXP-2791, design revision 3): an agent asking to
//! run one EFFECT op of a provider package (send, pay, delete, launch…)
//! goes through the same policy as a secret use: the same consumer from the
//! channel, the same sealed prompt and [`Proof`], the same log. The fixture
//! is `packages/ede/fixtures/secrets-act.json`.
//!
//! - **Its own subject**, [`ActRequest`]: a provider (package id AND content
//!   hash: another hash is another provider), an op (its declared id), a
//!   destination ([`Target`]: a closed kind and the exact id the op will
//!   act on) and the class the package declared. A grant's scope is
//!   (provider, op, destination kind, destination id), matched exactly: no
//!   pattern and no "any destination", so "send, to anyone" is not one
//!   grant. An op with no destination (`none`) is only ever allowed `once`.
//! - **Names are untrusted.** The provider's, the op's and the
//!   destination's display names and the session's title come from a
//!   package's manifest or from the agent: the prompt shows each on its own
//!   labelled line, escaped by [`shown_text`], never inside our sentence
//!   ([`crate::sealed::act_view`] composes the sentence from fixed words).
//! - **Lifetimes: `once` and `session` only**, held in this policy's memory.
//!   There is no store for action grants: a `standing` one cannot be made
//!   (a session choosing it is refused [`DenyReason::StandingForAgent`]),
//!   and none can be planted in a file an agent's shell can write (#EDE-145).
//! - **Per call.** A call of a class in [`ActClass::CONFIRM_PER_CALL`]
//!   (sending to people, paying, deleting), to a destination in
//!   [`TargetKind::CONFIRM_PER_CALL`] (a room, a person), or of no declared
//!   class is
//!   asked every time, also under a session grant, while
//!   [`CONFIRM_IRREVERSIBLE_PER_CALL`] is on (the default; the one line to
//!   change if the answer is the other one). Such a prompt offers Deny and
//!   Allow once, and shows the call's arguments as the mount will send
//!   them ([`Arguments`], rendered by [`render_text`], [`render_list`],
//!   [`render_fields`]); the allowance is bound to their SHA-256 and
//!   [`Policy::confirm_act`] refuses other bytes
//!   ([`DenyReason::ArgumentsChanged`]). **What the person allows, they
//!   have seen:** a per-call call whose text would be shortened, or whose
//!   list or object is shown only as kind and size, is refused
//!   ([`DenyReason::ArgumentsTooLarge`]); only an attachment (bytes) stays
//!   kind and size, and the prompt says it cannot be seen there. Outside
//!   per call the prompt may shorten (a grant covers later calls anyway).
//! - **Labels are facts, never inputs.** [`Label`]s (`untrusted:<provider>`)
//!   held by the consumer's tree go onto the prompt as one fixed fact line
//!   and into the log; nothing in [`Policy::decide_act`],
//!   [`Policy::approve_act`] or [`Policy::confirm_act`] reads them for the
//!   decision (revision 3: a tree is never shown clean, so a label can only
//!   ever say "has read", and one tier is all there is).
//! - **Consumers.** An agent's session tree (its root) and the person; an
//!   app (a package) is refused ([`DenyReason::NotForApps`]). The person's
//!   calls always ask and are only ever allowed once.
//!
//! The log gets one line per refusal, prompt, approval and allowed call:
//! consumer, provider, op, destination, class, labels held, grant and
//! lifetime. Never an argument, a name or the arguments' hash.

use super::*;

/// Calls of the classes in [`ActClass::CONFIRM_PER_CALL`] by an agent are
/// confirmed per call (with their arguments), also under a session grant.
/// Danny's decision, provisionally "yes" (#EXP-2791): `false` here makes
/// them ride a session grant like `other`. An undeclared class is
/// confirmed per call either way.
pub const CONFIRM_IRREVERSIBLE_PER_CALL: bool = true;

/// Arguments a prompt shows at most.
pub const MAX_ARGS: usize = 16;
/// Characters one argument's rendering shows at most (each line counts one
/// more, for its break).
pub const MAX_ARG_SHOWN: usize = 1000;
/// Characters all arguments' renderings show at most, together.
pub const MAX_ARGS_SHOWN: usize = 4000;
/// The longest destination id.
pub const MAX_TARGET_ID: usize = 256;
/// Labels the prompt names; more are counted.
pub const MAX_FACTS: usize = 8;
/// Items of a list, or fields of an object, a prompt shows at most.
pub const MAX_ITEMS: usize = 32;

/// What an op does, as the package declares it (a closed word).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActClass {
    SendsToPeople,
    Pays,
    Deletes,
    /// An effect that is none of these.
    Other,
}

impl ActClass {
    pub const ALL: [ActClass; 4] = [Self::SendsToPeople, Self::Pays, Self::Deletes, Self::Other];

    /// THE list of classes confirmed per call (the fixture's
    /// `classes.confirmPerCall`; the prompt reads it too).
    pub const CONFIRM_PER_CALL: [ActClass; 3] = [Self::SendsToPeople, Self::Pays, Self::Deletes];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::SendsToPeople => "sends_to_people",
            Self::Pays => "pays",
            Self::Deletes => "deletes",
            Self::Other => "other",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|c| c.as_str() == s)
    }
}

/// Whether a call of `class` (`None` = the package declared none) to a
/// destination of `kind` is confirmed per call, with `confirm_irreversible`
/// the setting. A room or a person is someone the call reaches whatever
/// the package declares (#382's review: `post(room, text, cc)` declared
/// `other` would otherwise ride one session grant), so it counts as
/// sending to people.
pub fn per_call(class: Option<ActClass>, kind: TargetKind, confirm_irreversible: bool) -> bool {
    match class {
        None => true,
        Some(c) => confirm_irreversible && (ActClass::CONFIRM_PER_CALL.contains(&c) || TargetKind::CONFIRM_PER_CALL.contains(&kind)),
    }
}

/// Whether the person may answer an action prompt with `choice`: Deny and
/// Allow once always; Allow for this session to an agent session, unless
/// the call is confirmed per call or has no destination; never standing.
pub fn act_choice_offered(choice: Choice, session: bool, per_call: bool, kind: TargetKind) -> bool {
    match choice {
        Choice::Deny | Choice::Once => true,
        Choice::Session => session && !per_call && kind != TargetKind::None,
        Choice::Standing => false,
    }
}

/// Where an op acts: a closed word the mount maps from the package.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TargetKind {
    Room,
    Person,
    Repository,
    Account,
    Url,
    /// The op names no destination.
    None,
}

impl TargetKind {
    pub const ALL: [TargetKind; 6] = [Self::Room, Self::Person, Self::Repository, Self::Account, Self::Url, Self::None];

    /// THE list of destination kinds confirmed per call whatever the class
    /// (the fixture's `classes.confirmPerCallDestinations`).
    pub const CONFIRM_PER_CALL: [TargetKind; 2] = [Self::Room, Self::Person];
}

/// A provider: its package id and the content hash it was installed at.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProviderRef {
    pub id: String,
    pub hash: String,
}

/// The provider as a request carries it; `name` is the package's own
/// (untrusted, display only).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Provider {
    pub id: String,
    pub hash: String,
    #[serde(default)]
    pub name: String,
}

impl Provider {
    pub fn key(&self) -> ProviderRef {
        ProviderRef { id: self.id.clone(), hash: self.hash.clone() }
    }
}

/// The op: its declared id (the key) and display name (untrusted).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Op {
    pub id: String,
    #[serde(default)]
    pub name: String,
}

/// Where the call acts: `id` the exact value the op sends (the grant's
/// key), `label` what the app shows for it (untrusted, display only).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Target {
    pub kind: TargetKind,
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub label: String,
}

/// What a non-text argument is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DataKind {
    Bytes,
    List,
    Object,
}

/// One argument as the prompt shows it. Made by [`render_text`],
/// [`render_data`] and [`render_secret`]; [`Policy::decide_act`] and the
/// sealed prompt refuse anything else.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum ArgValue {
    /// Text, one entry per line, each escaped by the display rule; `cut` =
    /// shortened at [`MAX_ARG_SHOWN`] (the mount's word: the policy never
    /// sees the whole value).
    Text { lines: Vec<String>, cut: bool },
    /// Bytes, a list or an object: its kind and size only. For a call
    /// confirmed per call only bytes (an attachment) may be shown so.
    Data { of: DataKind, size: u64 },
    /// A list of scalars, every item shown, each escaped as a text line.
    List { items: Vec<String> },
    /// An object flattened one level: each scalar field's key and value,
    /// escaped as text lines.
    Fields { fields: Vec<ArgField> },
    /// A secret slot the mount fills: its name, never a value.
    Secret { slot: String },
}

/// One field of an object argument.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ArgField {
    pub key: String,
    pub value: String,
}

impl ArgValue {
    /// The characters it shows (each text line one more, for its break).
    fn shown_len(&self) -> usize {
        match self {
            Self::Text { lines, .. } => lines.iter().map(|l| l.chars().count() + 1).sum(),
            Self::List { items } => items.iter().map(|l| l.chars().count() + 1).sum(),
            Self::Fields { fields } => fields.iter().map(|f| f.key.chars().count() + f.value.chars().count() + 2).sum(),
            Self::Data { .. } => 1,
            Self::Secret { slot } => slot.chars().count(),
        }
    }
}

/// One argument: the op's parameter name and its rendering.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Argument {
    pub name: String,
    pub value: ArgValue,
}

/// The call's arguments as the mount will send them, in declaration
/// order, and `sha256`: lowercase hex of the exact bytes it sends (its
/// canonical form), which a `once` allowance is bound to.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Arguments {
    pub values: Vec<Argument>,
    pub sha256: String,
}

/// `value` as the prompt shows a text argument: split at line feeds, each
/// line escaped as [`escaped_text`] escapes (a carriage return, a hidden
/// character and a backslash show as codes), shortened with `cut` once it
/// would show more than [`MAX_ARG_SHOWN`] characters.
pub fn render_text(value: &str) -> ArgValue {
    let mut lines = Vec::new();
    let mut used = 0;
    for raw in value.split('\n') {
        let line = escaped_text(raw);
        let len = line.chars().count() + 1;
        if used + len <= MAX_ARG_SHOWN {
            used += len;
            lines.push(line);
            continue;
        }
        // The longest prefix that still fits, escaped on its own terms.
        let chars: Vec<char> = raw.chars().collect();
        let mut n = chars.len().min(MAX_ARG_SHOWN);
        while n > 0 {
            let prefix = escaped_text(&chars[..n].iter().collect::<String>());
            if used + prefix.chars().count() < MAX_ARG_SHOWN {
                lines.push(prefix);
                break;
            }
            n -= 1;
        }
        return ArgValue::Text { lines, cut: true };
    }
    ArgValue::Text { lines, cut: false }
}

/// A list of scalars (numbers and booleans as their text), every item
/// shown, each escaped as one line; never cut ([`arguments_ok`] refuses
/// one over the limits).
pub fn render_list<S: AsRef<str>>(items: &[S]) -> ArgValue {
    ArgValue::List { items: items.iter().map(|i| escaped_text(i.as_ref())).collect() }
}

/// An object whose fields are scalars, flattened one level: each key and
/// value escaped as one line; never cut. A field that is itself a list
/// or an object cannot be shown so: the mount renders the argument with
/// [`render_data`] instead, which a per-call call refuses.
pub fn render_fields<K: AsRef<str>, V: AsRef<str>>(fields: &[(K, V)]) -> ArgValue {
    ArgValue::Fields { fields: fields.iter().map(|(k, v)| ArgField { key: escaped_text(k.as_ref()), value: escaped_text(v.as_ref()) }).collect() }
}

/// A non-text argument: its kind and size only.
pub fn render_data(of: DataKind, size: u64) -> ArgValue {
    ArgValue::Data { of, size }
}

/// A secret slot: its name as the prompt shows names.
pub fn render_secret(slot: &str) -> ArgValue {
    ArgValue::Secret { slot: shown_text(slot).0 }
}

/// A line [`render_text`] makes: empty, or [`escaped_text`] of what it shows.
fn rendered_line(line: &str) -> bool {
    line.is_empty() || crate::sealed::unescape(line).is_some_and(|raw| !raw.contains('\n') && escaped_text(&raw) == line)
}

/// An op's or a parameter's declared id: `^[a-z][a-zA-Z0-9_]{0,63}$`.
pub fn op_id(s: &str) -> bool {
    let mut chars = s.chars();
    chars.next().is_some_and(|c| c.is_ascii_lowercase()) && s.len() <= 64 && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// 64 lowercase hex digits.
pub fn hex64(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// A destination id: 1 to [`MAX_TARGET_ID`] characters, none of which the
/// display rule refuses (it is shown as is); empty exactly for `none`.
pub fn target_ok(target: &Target) -> bool {
    match target.kind {
        TargetKind::None => target.id.is_empty() && target.label.is_empty(),
        _ => !target.id.is_empty() && target.id.chars().count() <= MAX_TARGET_ID && unsafe_at(&target.id).is_empty(),
    }
}

/// The arguments are the renderers' ([`render_text`], [`render_list`],
/// [`render_fields`], [`render_data`], [`render_secret`]), within the
/// limits; for a call confirmed per call (`per_call`) also shown whole:
/// no text shortened, no list or object as kind and size.
pub fn arguments_ok(args: &Arguments, per_call: bool) -> Result<(), DenyReason> {
    if !hex64(&args.sha256) {
        return Err(DenyReason::Malformed);
    }
    if args.values.len() > MAX_ARGS {
        return Err(DenyReason::ArgumentsTooLarge);
    }
    let mut total = 0;
    for a in &args.values {
        if !op_id(&a.name) {
            return Err(DenyReason::Malformed);
        }
        match &a.value {
            ArgValue::Text { lines, cut } => {
                if lines.is_empty() || !lines.iter().all(|l| rendered_line(l)) {
                    return Err(DenyReason::Malformed);
                }
                if per_call && *cut {
                    return Err(DenyReason::ArgumentsTooLarge);
                }
            }
            ArgValue::List { items } => {
                if !items.iter().all(|l| rendered_line(l)) {
                    return Err(DenyReason::Malformed);
                }
                if items.len() > MAX_ITEMS {
                    return Err(DenyReason::ArgumentsTooLarge);
                }
            }
            ArgValue::Fields { fields } => {
                if !fields.iter().all(|f| !f.key.is_empty() && rendered_line(&f.key) && rendered_line(&f.value)) {
                    return Err(DenyReason::Malformed);
                }
                // One key twice: which value the receiving service takes is
                // unknowable (escaping is one-to-one, so rendered keys compare).
                let keys: BTreeSet<&str> = fields.iter().map(|f| f.key.as_str()).collect();
                if keys.len() != fields.len() {
                    return Err(DenyReason::Malformed);
                }
                if fields.len() > MAX_ITEMS {
                    return Err(DenyReason::ArgumentsTooLarge);
                }
            }
            ArgValue::Data { of, .. } => {
                if per_call && *of != DataKind::Bytes {
                    return Err(DenyReason::ArgumentsTooLarge);
                }
            }
            ArgValue::Secret { slot } => {
                if crate::sealed::shown_valid(slot).is_none() {
                    return Err(DenyReason::Malformed);
                }
            }
        }
        let len = a.value.shown_len();
        if len > MAX_ARG_SHOWN {
            return Err(DenyReason::ArgumentsTooLarge);
        }
        total += len;
    }
    if total > MAX_ARGS_SHOWN {
        return Err(DenyReason::ArgumentsTooLarge);
    }
    Ok(())
}

/// One call as the mount asks for it. Nothing in it names the consumer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActRequest {
    pub provider: Provider,
    pub op: Op,
    pub destination: Target,
    /// `None` = the package declared no class (confirmed per call).
    pub class: Option<ActClass>,
    pub arguments: Arguments,
    /// The asking session's title (the agent's own words; ignored for the
    /// person).
    pub asker: String,
}

impl ActRequest {
    /// A request as it arrives: `{provider: {id, hash, name}, op: {id,
    /// name}, destination: {kind, id, label}, class, arguments: {values,
    /// sha256}, asker}`. Any other field (a `consumer` too) or an unknown
    /// class is malformed; a malformed request still names what it can for
    /// the log ([`ActRequest::parse`] returns no request then).
    pub fn parse(value: &Value) -> Result<Self, DenyReason> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Raw {
            provider: Provider,
            op: Op,
            destination: Target,
            #[serde(default)]
            class: Option<String>,
            arguments: Arguments,
            #[serde(default)]
            asker: String,
        }
        let raw: Raw = serde_json::from_value(value.clone()).map_err(|_| DenyReason::Malformed)?;
        let class = match raw.class {
            None => None,
            Some(c) => Some(ActClass::parse(&c).ok_or(DenyReason::Malformed)?),
        };
        Ok(Self { provider: raw.provider, op: raw.op, destination: raw.destination, class, arguments: raw.arguments, asker: raw.asker })
    }

    /// The grant's scope this call needs.
    pub fn scope(&self) -> ActScope {
        ActScope { provider: self.provider.key(), op: self.op.id.clone(), kind: self.destination.kind, target: self.destination.id.clone() }
    }

    /// Ids, hash, destination and arguments well formed (names are shown
    /// escaped, never refused).
    fn check(&self, per_call: bool) -> Result<(), DenyReason> {
        if !display_safe(&self.provider.id) || !hex64(&self.provider.hash) || !op_id(&self.op.id) || !target_ok(&self.destination) {
            return Err(DenyReason::Malformed);
        }
        arguments_ok(&self.arguments, per_call)
    }
}

/// What an action grant covers: exactly one provider (at one hash), one
/// op, one destination. A `session` grant is held by the session TREE's
/// root (the consumer is the root): sessions it starts ride it.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ActScope {
    pub provider: ProviderRef,
    pub op: String,
    pub kind: TargetKind,
    pub target: String,
}

/// A label the consumer's tree holds: a fact about what it has read.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Label {
    source: String,
}

impl Label {
    /// `untrusted:<source>`: the tree has read content from provider `source`.
    pub fn untrusted(source: &str) -> Self {
        Self { source: source.to_owned() }
    }

    pub fn source(&self) -> &str {
        &self.source
    }

    /// As the log writes it (the source escaped and capped).
    pub fn as_line(&self) -> String {
        format!("untrusted:{}", logged(&self.source))
    }
}

fn label_lines(labels: &BTreeSet<Label>) -> Vec<String> {
    labels.iter().map(Label::as_line).collect()
}

/// An action grant: `once` (exactly one call, these arguments) or
/// `session` (the scope, until the session ends). Memory only.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ActGrant {
    pub id: GrantId,
    pub holder: Holder,
    pub scope: ActScope,
    pub lifetime: Lifetime,
    pub created: UnixTime,
    pub created_tick: u64,
    /// A `once` grant's arguments.
    pub arguments_sha256: Option<String>,
}

impl ActGrant {
    pub fn live(&self, tick: u64) -> bool {
        let ttl = if self.lifetime == Lifetime::Once { ONCE_TTL } else { SESSION_TTL };
        tick >= self.created_tick && tick < self.created_tick.saturating_add(ticks(ttl))
    }

    /// A session grant of this consumer for exactly this scope.
    fn covers(&self, consumer: &Consumer, scope: &ActScope) -> bool {
        self.lifetime == Lifetime::Session && matches!(self.holder, Holder::Session { .. }) && self.holder.matches(consumer) && self.scope == *scope && scope.kind != TargetKind::None
    }
}

/// What the sealed prompt shows of an action (the policy's and the
/// prompt's side serialise this one struct: one digest).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShownAct {
    /// The session's title, escaped (absent for the person).
    pub asker: Option<String>,
    pub provider: Provider,
    pub op: Op,
    pub destination: Target,
    pub class: Option<ActClass>,
    /// Confirmed per call: Deny and Allow once only, for these arguments.
    pub per_call: bool,
    /// The labels' sources, escaped, sorted, at most [`MAX_FACTS`].
    pub facts: Vec<String>,
    /// Labels beyond those.
    pub more_facts: u32,
    pub arguments: Arguments,
    /// A name had to be escaped or shortened.
    pub marked: bool,
}

impl ShownAct {
    fn of(consumer: &Consumer, request: &ActRequest, labels: &BTreeSet<Label>, per_call: bool) -> Self {
        let mut marked = false;
        let mut show = |s: &str| {
            let (t, m) = shown_text(s);
            marked |= m;
            t
        };
        let asker = consumer.session().map(|_| show(&request.asker));
        let provider = Provider { id: request.provider.id.clone(), hash: request.provider.hash.clone(), name: show(&request.provider.name) };
        let op = Op { id: request.op.id.clone(), name: show(&request.op.name) };
        let destination = match request.destination.kind {
            TargetKind::None => request.destination.clone(),
            _ => Target { kind: request.destination.kind, id: request.destination.id.clone(), label: show(&request.destination.label) },
        };
        let mut facts: Vec<String> = labels.iter().map(|l| show(l.source())).collect();
        facts.sort();
        facts.dedup();
        let more = facts.len().saturating_sub(MAX_FACTS) as u32;
        facts.truncate(MAX_FACTS);
        Self { asker, provider, op, destination, class: request.class, per_call, facts, more_facts: more, arguments: request.arguments.clone(), marked }
    }
}

/// What [`Policy::decide_act`] says.
#[derive(Debug)]
pub enum ActDecision {
    /// A session grant covers it; the call still needs [`Policy::confirm_act`].
    Allow { allowance: ActAllowance },
    /// The person must answer this prompt.
    Ask { ticket: Prompt },
    Deny { reason: DenyReason },
}

/// A decided call with the grant that covers it; [`Policy::confirm_act`]
/// consumes it. No `Clone`, no public constructor.
#[derive(Debug)]
pub struct ActAllowance {
    grant: GrantId,
    lifetime: Lifetime,
    consumer: Consumer,
    request: ActRequest,
    ticket: Option<TicketId>,
}

impl ActAllowance {
    pub fn grant(&self) -> GrantId {
        self.grant
    }
    pub fn lifetime(&self) -> Lifetime {
        self.lifetime
    }
    pub fn consumer(&self) -> &Consumer {
        &self.consumer
    }
    pub fn request(&self) -> &ActRequest {
        &self.request
    }
}

/// What [`Policy::approve_act`] produced.
#[derive(Debug)]
pub enum ActApproval {
    Denied,
    Granted { grant: ActGrant, allowance: ActAllowance },
}

/// A call that passed [`Policy::confirm_act`]: checked again and logged.
/// The mount runs the call only with one, and only with the arguments it
/// confirmed.
#[derive(Debug)]
pub struct ActCleared {
    grant: GrantId,
    lifetime: Lifetime,
    scope: ActScope,
}

impl ActCleared {
    pub fn grant(&self) -> GrantId {
        self.grant
    }
    pub fn lifetime(&self) -> Lifetime {
        self.lifetime
    }
    pub fn scope(&self) -> &ActScope {
        &self.scope
    }
}

/// The log's line for an action.
pub(crate) fn act_entry(consumer: &Consumer, request: &ActRequest, labels: &BTreeSet<Label>, per_call: bool, outcome: Outcome) -> Entry {
    let mut entry = Entry::new(outcome).consumer(consumer);
    entry.act = Some(crate::audit::ActLine {
        provider: ProviderRef { id: logged(&request.provider.id), hash: logged(&request.provider.hash) },
        op: logged(&request.op.id),
        destination: crate::audit::TargetLine { kind: request.destination.kind, id: if request.destination.id.is_empty() { String::new() } else { logged(&request.destination.id) } },
        class: request.class,
        per_call: Some(per_call),
    });
    entry.labels = Some(label_lines(labels));
    entry
}

impl Policy {
    /// Decides one call of `consumer` (from the channel; for an agent its
    /// tree's root session). `labels` are what the tree has read: they go
    /// onto the prompt and into the log and decide nothing.
    pub fn decide_act(&mut self, consumer: &Consumer, labels: &BTreeSet<Label>, request: ActRequest, now: Now) -> ActDecision {
        let now = self.clock(now);
        if let Err(reason) = self.sweep(now) {
            return ActDecision::Deny { reason };
        }
        let per_call = per_call(request.class, request.destination.kind, self.confirm_irreversible);
        let deny = |this: &mut Self, reason: DenyReason, request: &ActRequest| {
            let _ = this.audit.record(act_entry(consumer, request, labels, per_call, Outcome::Denied).reason(reason), now);
            ActDecision::Deny { reason }
        };
        if consumer.is_package() {
            return deny(self, DenyReason::NotForApps, &request);
        }
        if consumer.session().is_some_and(|s| self.ended.contains(s)) {
            return deny(self, DenyReason::SessionEnded, &request);
        }
        if let Err(reason) = request.check(per_call) {
            return deny(self, reason, &request);
        }
        if consumer.session().is_some() && !per_call {
            let scope = request.scope();
            if let Some(g) = self.act_grants.iter().find(|g| g.live(now.tick) && g.covers(consumer, &scope)) {
                return ActDecision::Allow { allowance: ActAllowance { grant: g.id, lifetime: g.lifetime, consumer: consumer.clone(), request, ticket: None } };
            }
        }
        if self.tickets.iter().filter(|t| t.consumer() == *consumer).count() >= MAX_PENDING {
            return deny(self, DenyReason::TooManyPending, &request);
        }
        let subject = PromptSubject::Act { consumer: consumer.clone(), act: ShownAct::of(consumer, &request, labels, per_call) };
        let prompt = match self.new_prompt(subject, now) {
            Ok(p) => p,
            Err(reason) => return deny(self, reason, &request),
        };
        // Logged before the prompt exists: no line, no prompt.
        if self.audit.record(act_entry(consumer, &request, labels, per_call, Outcome::Asked).ticket(prompt.ticket), now).is_err() {
            return ActDecision::Deny { reason: DenyReason::LogFailed };
        }
        self.tickets.push(Ticket { prompt: prompt.clone(), created: now.tick, expires: now.tick.saturating_add(ticks(TICKET_TTL)), kind: TicketKind::Act { consumer: consumer.clone(), request, labels: labels.clone(), per_call } });
        ActDecision::Ask { ticket: prompt }
    }

    /// The person's answer to an action prompt; the ticket is spent. Offered
    /// by [`act_choice_offered`]; `standing` for an agent is refused
    /// [`DenyReason::StandingForAgent`].
    pub fn approve_act(&mut self, ticket: TicketId, digest: Digest, choice: Choice, proof: Proof, now: Now) -> Result<ActApproval, DenyReason> {
        let now = self.clock(now);
        self.sweep(now)?;
        let t = self.take_ticket(ticket, digest, Want::Act, Answer::Use(choice), proof, now)?;
        let TicketKind::Act { consumer, request, labels, per_call } = t.kind else {
            unreachable!("take_ticket checked the kind")
        };
        let entry = |outcome| act_entry(&consumer, &request, &labels, per_call, outcome).ticket(ticket);
        if choice == Choice::Deny {
            self.audit.record(entry(Outcome::Denied).reason(DenyReason::PersonDenied), now).map_err(|_| DenyReason::LogFailed)?;
            return Ok(ActApproval::Denied);
        }
        let refuse = |this: &mut Self, reason: DenyReason| {
            let _ = this.audit.record(entry(Outcome::Denied).reason(reason), now);
            Err(reason)
        };
        let session = consumer.session().is_some();
        if choice == Choice::Standing && session {
            return refuse(self, DenyReason::StandingForAgent);
        }
        if !act_choice_offered(choice, session, per_call, request.destination.kind) {
            return refuse(self, DenyReason::ChoiceNotAllowed);
        }
        if consumer.session().is_some_and(|s| self.ended.contains(s)) {
            return refuse(self, DenyReason::SessionEnded);
        }
        let id = match random() {
            Ok(id) => GrantId(id),
            Err(reason) => return refuse(self, reason),
        };
        let lifetime = if choice == Choice::Session { Lifetime::Session } else { Lifetime::Once };
        let arguments_sha256 = (lifetime == Lifetime::Once).then(|| request.arguments.sha256.clone());
        let grant = ActGrant { id, holder: Holder::of(&consumer), scope: request.scope(), lifetime, created: now.wall, created_tick: now.tick, arguments_sha256 };
        // Logged first: a grant that is not logged is not made.
        self.audit.record(entry(Outcome::Approved).lifetime(lifetime).grant(id), now).map_err(|_| DenyReason::LogFailed)?;
        match lifetime {
            Lifetime::Session => self.act_grants.push(grant.clone()),
            _ => self.act_once.push(grant.clone()),
        }
        Ok(ActApproval::Granted { grant, allowance: ActAllowance { grant: id, lifetime, consumer, request, ticket: Some(ticket) } })
    }

    /// The second check, right before the call: the session, the grant
    /// (there, live, covering) and, for a `once`, the arguments: `sending`
    /// is the SHA-256 (hex) of the bytes the mount is about to send, and
    /// must be what the person saw. Then the line (`allowed`, or `spent`
    /// for a `once`, gone after this); only then an [`ActCleared`].
    /// `labels` = what the tree holds NOW (the log's only).
    pub fn confirm_act(&mut self, allowance: ActAllowance, labels: &BTreeSet<Label>, sending: &str, now: Now) -> Result<ActCleared, DenyReason> {
        let now = self.clock(now);
        let ActAllowance { grant: grant_id, lifetime, consumer, request, ticket } = allowance;
        let per_call = per_call(request.class, request.destination.kind, self.confirm_irreversible);
        let scope = request.scope();
        let checked = self.sweep(now).and_then(|_| {
            if consumer.session().is_some_and(|s| self.ended.contains(s)) {
                return Err(DenyReason::SessionEnded);
            }
            let list = if lifetime == Lifetime::Once { &self.act_once } else { &self.act_grants };
            let g = list.iter().find(|g| g.id == grant_id).ok_or(DenyReason::Revoked)?;
            if g.lifetime != lifetime || g.scope != scope || !g.holder.matches(&consumer) {
                return Err(DenyReason::Revoked);
            }
            if !g.live(now.tick) {
                return Err(DenyReason::GrantExpired);
            }
            match &g.arguments_sha256 {
                Some(seen) if seen.as_str() != sending || request.arguments.sha256 != sending => Err(DenyReason::ArgumentsChanged),
                Some(_) => Ok(()),
                // A session grant rides only where no call is confirmed
                // on its own (the setting may have changed since).
                None if per_call => Err(DenyReason::Revoked),
                None => Ok(()),
            }
        });
        let base = |outcome| {
            let e = act_entry(&consumer, &request, labels, per_call, outcome).lifetime(lifetime).grant(grant_id);
            match ticket {
                Some(t) => e.ticket(t),
                None => e,
            }
        };
        if let Err(reason) = checked {
            let _ = self.audit.record(base(Outcome::Denied).reason(reason), now);
            return Err(reason);
        }
        let outcome = if lifetime == Lifetime::Once { Outcome::Spent } else { Outcome::Allowed };
        self.audit.record(base(outcome), now).map_err(|_| DenyReason::LogFailed)?;
        if lifetime == Lifetime::Once {
            self.act_once.retain(|g| g.id != grant_id);
        }
        Ok(ActCleared { grant: grant_id, lifetime, scope })
    }

    /// An allowance the caller will not use (a refusal after the decision,
    /// an early return): a `once` grant ends now, logged `expired`
    /// (`cancelled`), instead of waiting out [`ONCE_TTL`]; a session grant
    /// stays (nothing of it was used).
    pub fn release_act(&mut self, allowance: ActAllowance, now: Now) -> Result<(), DenyReason> {
        let now = self.clock(now);
        let ActAllowance { grant, lifetime, consumer, request, ticket } = allowance;
        if lifetime != Lifetime::Once || !self.act_once.iter().any(|g| g.id == grant) {
            return Ok(());
        }
        self.act_once.retain(|g| g.id != grant);
        let per_call = per_call(request.class, request.destination.kind, self.confirm_irreversible);
        let mut entry = act_entry(&consumer, &request, &BTreeSet::new(), per_call, Outcome::Expired).reason(DenyReason::Cancelled).lifetime(lifetime).grant(grant);
        entry.labels = None;
        if let Some(t) = ticket {
            entry = entry.ticket(t);
        }
        self.audit.record(entry, now).map_err(|_| DenyReason::LogFailed)
    }

    /// The action grants alive now.
    pub fn act_grants(&self, now: Now) -> Vec<ActGrant> {
        let tick = self.high.max(now.tick);
        self.act_grants.iter().chain(&self.act_once).filter(|g| g.live(tick)).cloned().collect()
    }
}
