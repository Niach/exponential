//! When an agent may call a provider's op (#EXP-2791,
//! `packages/emcp/fixtures/provider-acts.json`): the decision, the digest a
//! confirmation is bound to, what the person is shown of the arguments and
//! which destination ids may be shown at all. Pure; the device's mount
//! (`coding::provider_mount`) is the one caller.
//!
//! The labels a session tree holds are no input of [`decide`]: a tree can
//! never be shown to be clean, so an agent is always treated as holding
//! untrusted text.

use serde_json::{Map, Value};
use sha2::{Digest, Sha256};

use super::audit::canonical_json;

/// What an effect op may do, in the fixture's order
/// (packages/ede/fixtures/secrets-act.json `classes`).
pub const CLASSES: &[&str] = &["sends_to_people", "pays", "deletes", "other"];
/// The classes confirmed on every call.
pub const CONFIRM_PER_CALL: &[&str] = &["sends_to_people", "pays", "deletes"];
/// Where an effect op acts (`destinationKinds`).
pub const DESTINATION_KINDS: &[&str] = &["none", "room", "person", "repository", "account", "url"];
/// Destinations where other people see the call: per call whatever the
/// class (`perCallDestinations`).
pub const PER_CALL_DESTINATIONS: &[&str] = &["person", "room"];
pub const MAX_ARGUMENTS: usize = 16;
/// Items of a list, or fields of a record, shown one by one.
pub const MAX_ITEMS: usize = 32;
/// Characters one argument shows at most (each line counts one more).
pub const MAX_ARGUMENT_SHOWN: usize = 1000;
pub const MAX_SHOWN_CHARACTERS: usize = 4000;
pub const DESTINATION_ID_MAX: usize = 256;

/// How long a grant an agent may hold lives. There is no standing one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lifetime {
    Once,
    Session,
}

impl Lifetime {
    pub fn name(self) -> &'static str {
        match self {
            Lifetime::Once => "once",
            Lifetime::Session => "session",
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        [Lifetime::Once, Lifetime::Session].into_iter().find(|l| l.name() == name)
    }
}

/// Why a call is refused (`reasons`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    ReadNotGranted,
    NoConfirmationPossible,
    NotConfirmed,
    LifetimeNotOffered,
    PersonDenied,
    Cancelled,
    ArgumentsChanged,
    ArgumentsTooLarge,
    Malformed,
    SessionEnded,
    RootNotHere,
    AuditFailed,
    Denied,
}

impl Reason {
    pub const ALL: &[Reason] = &[
        Reason::ReadNotGranted,
        Reason::NoConfirmationPossible,
        Reason::NotConfirmed,
        Reason::LifetimeNotOffered,
        Reason::PersonDenied,
        Reason::Cancelled,
        Reason::ArgumentsChanged,
        Reason::ArgumentsTooLarge,
        Reason::Malformed,
        Reason::SessionEnded,
        Reason::RootNotHere,
        Reason::AuditFailed,
        Reason::Denied,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Reason::ReadNotGranted => "read_not_granted",
            Reason::NoConfirmationPossible => "no_confirmation_possible",
            Reason::NotConfirmed => "not_confirmed",
            Reason::LifetimeNotOffered => "lifetime_not_offered",
            Reason::PersonDenied => "person_denied",
            Reason::Cancelled => "cancelled",
            Reason::ArgumentsChanged => "arguments_changed",
            Reason::ArgumentsTooLarge => "arguments_too_large",
            Reason::Malformed => "malformed",
            Reason::SessionEnded => "session_ended",
            Reason::RootNotHere => "root_not_here",
            Reason::AuditFailed => "audit_failed",
            Reason::Denied => "denied",
        }
    }

    /// A policy's reason word (`reasonAliases`); one this list does not
    /// know still denies.
    pub fn of(name: &str) -> Self {
        if matches!(name, "ticket_expired" | "unanswered") {
            return Reason::NotConfirmed;
        }
        Self::ALL.iter().copied().find(|r| r.name() == name).unwrap_or(Reason::Denied)
    }
}

/// What the policy said.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answer {
    /// Allowed; None = a lifetime no agent can hold.
    Allow(Option<Lifetime>),
    Deny(Reason),
    /// Nobody answered within the call's deadline.
    Timeout,
}

/// One call by an AGENT, as the rule sees it (a person acting from a screen
/// is another path; nothing here can claim to be one).
#[derive(Clone, Debug)]
pub struct ActInput<'a> {
    /// An op of class `effect`.
    pub effect: bool,
    /// The person granted reading this provider.
    pub read_granted: bool,
    /// The op's `actClass`; None = undeclared.
    pub class: Option<&'a str>,
    /// The kind of the op's `destination`.
    pub destination: Option<&'a str>,
    /// Somebody can be asked on this device.
    pub broker: bool,
    /// The session tree's root runs on this device now.
    pub root_here: bool,
    /// None = the policy was not asked yet.
    pub answer: Option<Answer>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Verdict {
    Run,
    Deny(Reason),
    /// Ask the policy, offering these lifetimes; `per_call` = on every
    /// call, with the real arguments.
    Ask { per_call: bool, lifetimes: &'static [Lifetime] },
}

/// Confirmed on every call: an irreversible class, one nobody declared (or
/// nobody knows), or a destination where other people see it.
pub fn confirms_per_call(class: Option<&str>, destination: Option<&str>) -> bool {
    class.is_none_or(|c| !CLASSES.contains(&c) || CONFIRM_PER_CALL.contains(&c)) || destination.is_some_and(|d| PER_CALL_DESTINATIONS.contains(&d))
}

/// The rule (`decideCases`).
pub fn decide(input: &ActInput<'_>) -> Verdict {
    if !input.effect {
        return if input.read_granted { Verdict::Run } else { Verdict::Deny(Reason::ReadNotGranted) };
    }
    if !input.broker {
        return Verdict::Deny(Reason::NoConfirmationPossible);
    }
    if !input.root_here {
        return Verdict::Deny(Reason::RootNotHere);
    }
    let per_call = confirms_per_call(input.class, input.destination);
    let lifetimes: &'static [Lifetime] = if per_call || matches!(input.destination, None | Some("none")) { &[Lifetime::Once] } else { &[Lifetime::Once, Lifetime::Session] };
    match &input.answer {
        None => Verdict::Ask { per_call, lifetimes },
        Some(Answer::Allow(Some(l))) if lifetimes.contains(l) => Verdict::Run,
        Some(Answer::Allow(_)) => Verdict::Deny(Reason::LifetimeNotOffered),
        Some(Answer::Deny(reason)) => Verdict::Deny(*reason),
        Some(Answer::Timeout) => Verdict::Deny(Reason::NotConfirmed),
    }
}

/// The digest a confirmation is bound to: lowercase hex SHA-256 of the
/// completed arguments' canonical JSON.
pub fn arguments_sha256(args: &Map<String, Value>) -> String {
    Sha256::digest(canonical_json(&Value::Object(args.clone())).as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

/// What the person is shown of one argument. Outside per call it may be cut,
/// or only kind and size.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Shown {
    /// A text's lines, or another scalar's JSON.
    Text { lines: Vec<String>, cut: bool },
    /// A list of scalars, every item.
    List(Vec<String>),
    /// A record of scalars, every field, by key.
    Fields(Vec<(String, String)>),
    /// A list (or a record: `object`) and how many items it has.
    Data { object: bool, size: usize },
}

impl Shown {
    /// The characters it takes (secrets-act.json's count).
    fn len(&self) -> usize {
        let chars = |s: &String| s.chars().count();
        match self {
            Shown::Text { lines, .. } => lines.iter().map(|l| chars(l) + 1).sum(),
            Shown::List(items) => items.iter().map(|i| chars(i) + 1).sum(),
            Shown::Fields(fields) => fields.iter().map(|(k, v)| chars(k) + chars(v) + 2).sum(),
            Shown::Data { .. } => 1,
        }
    }
}

/// One argument as the person is shown it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShownArgument {
    pub name: String,
    pub value: Shown,
}

fn scalar(value: &Value) -> Option<String> {
    match value {
        Value::Array(_) | Value::Object(_) => None,
        Value::String(text) => Some(text.clone()),
        other => Some(canonical_json(other)),
    }
}

/// The value shown whole, if it can be.
fn whole(value: &Value) -> Option<Shown> {
    let shown = match value {
        Value::Array(items) if items.len() <= MAX_ITEMS => Shown::List(items.iter().map(scalar).collect::<Option<_>>()?),
        Value::Object(fields) if fields.len() <= MAX_ITEMS => {
            let mut fields = fields.iter().map(|(k, v)| Some((k.clone(), scalar(v)?))).collect::<Option<Vec<_>>>()?;
            fields.sort();
            Shown::Fields(fields)
        }
        _ => Shown::Text { lines: scalar(value)?.split('\n').map(String::from).collect(), cut: false },
    };
    (shown.len() <= MAX_ARGUMENT_SHOWN).then_some(shown)
}

/// The value cut or as kind and size, for a call outside per call.
fn shortened(value: &Value) -> Shown {
    let text = match value {
        Value::Array(items) => return Shown::Data { object: false, size: items.len() },
        Value::Object(fields) => return Shown::Data { object: true, size: fields.len() },
        other => scalar(other).unwrap_or_default(),
    };
    let (mut lines, mut used) = (Vec::new(), 0);
    for line in text.split('\n') {
        let left = MAX_ARGUMENT_SHOWN.saturating_sub(used + 1);
        let len = line.chars().count();
        if len > left {
            if left > 0 {
                lines.push(line.chars().take(left).collect());
            }
            break;
        }
        used += len + 1;
        lines.push(line.into());
    }
    Shown::Text { lines, cut: true }
}

/// A name the secrets prompt takes as an argument's (`^[a-z][a-zA-Z0-9_]{0,63}$`).
fn op_id(name: &str) -> bool {
    let mut chars = name.chars();
    chars.next().is_some_and(|c| c.is_ascii_lowercase()) && name.len() <= 64 && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// A list or record the prompt can draw line by line: no item or value with
/// a line break, no empty key.
fn drawable(shown: &Shown) -> bool {
    match shown {
        Shown::List(items) => !items.iter().any(|i| i.contains('\n')),
        Shown::Fields(fields) => !fields.iter().any(|(k, v)| k.is_empty() || v.contains('\n')),
        _ => true,
    }
}

/// The arguments as the person is shown them, in `order` (the op's
/// declaration order; names it misses follow by name) (`argumentCases`).
/// For a per-call op whole, or refused.
pub fn shown_arguments(args: &Map<String, Value>, order: &[&str], per_call: bool) -> Result<Vec<ShownArgument>, Reason> {
    let mut names: Vec<&str> = order.iter().copied().filter(|n| args.contains_key(*n)).collect();
    let mut rest: Vec<&str> = args.keys().map(String::as_str).filter(|n| !order.contains(n)).collect();
    rest.sort();
    names.extend(rest);
    let mut shown = Vec::new();
    for name in names {
        if !op_id(name) {
            return Err(Reason::Malformed);
        }
        let value = &args[name];
        let value = match whole(value) {
            Some(shown) if drawable(&shown) => shown,
            Some(_) if per_call => return Err(Reason::Malformed),
            None if per_call => return Err(Reason::ArgumentsTooLarge),
            _ => shortened(value),
        };
        shown.push(ShownArgument { name: name.into(), value });
    }
    if shown.len() > MAX_ARGUMENTS || shown.iter().map(|a| a.value.len()).sum::<usize>() > MAX_SHOWN_CHARACTERS {
        return Err(Reason::ArgumentsTooLarge);
    }
    Ok(shown)
}

/// A destination id a person can be shown as it is (`destinationIdCases`).
pub fn destination_id_ok(id: &str) -> bool {
    let plain = |c: char| (c.is_alphanumeric() && !matches!(c, '\u{115F}' | '\u{1160}' | '\u{3164}' | '\u{FFA0}')) || (c.is_ascii_punctuation() && c != '\\');
    id.chars().count() <= DESTINATION_ID_MAX && id.split(' ').all(|word| !word.is_empty() && word.chars().all(plain))
}
