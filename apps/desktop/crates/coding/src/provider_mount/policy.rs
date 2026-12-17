//! The person's policy for provider actions, as the mount asks it.
//!
//! The policy itself is `ede-secrets` (`policy::act`,
//! `packages/ede/fixtures/secrets-act.json`): its broker decides, shows the
//! sealed prompt and holds the grants in memory. This is the seam it plugs
//! into, shaped like its API (`decide_act`, `confirm_act`, `cancel`); until
//! it is wired every device has [`NoBroker`].

use std::collections::BTreeSet;
use std::time::Duration;

use emcp::contract::provider_acts::ShownArgument;

use super::labels::Label;

/// Who asks: the session TREE, by its root. Children act under the root's
/// grants; the broker builds its consumer from this id, never from anything
/// an agent wrote.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActConsumer {
    pub root_id: String,
}

/// One call, as the policy and the person see it. Every name in it comes
/// from a package or an agent and is untrusted text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActRequest {
    pub provider_id: String,
    /// 64 lowercase hex: another hash is another provider.
    pub provider_hash: String,
    pub provider_name: String,
    pub op: String,
    /// `none` with an empty id: the op acts on this device only.
    pub destination_kind: String,
    pub destination_id: String,
    /// The op's `actClass`; None = undeclared.
    pub class: Option<String>,
    /// The arguments as the person is shown them; for a per-call op always
    /// whole. The broker's renderers escape them.
    pub arguments: Vec<ShownArgument>,
    /// The digest of the exact canonical bytes
    /// ([`emcp::contract::provider_acts::arguments_sha256`]).
    pub arguments_sha256: String,
    /// The session's title.
    pub asker: String,
}

/// An open question.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ticket(pub String);

/// A yes that was not used yet. No `Clone`: [`ActPolicy::confirm_act`]
/// consumes it.
#[derive(Debug)]
pub struct ActAllowance {
    pub id: String,
    /// The policy's word (`once`, `session`).
    pub lifetime: String,
}

#[derive(Debug)]
pub enum ActDecision {
    /// A grant the tree holds covers it.
    Allow(ActAllowance),
    /// The person must answer.
    Ask(Ticket),
    /// The policy's reason word.
    Deny(String),
}

/// The person's answer to a [`Ticket`].
#[derive(Debug)]
pub enum ActAnswer {
    Allow(ActAllowance),
    Deny(String),
}

/// A call that may be sent now: checked again and logged by the policy.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActCleared {
    pub grant: String,
    pub lifetime: String,
}

/// The policy. Labels are facts for its prompt and its log. The person's
/// answer is waited for in [`Self::answer`], a slice at a time, and can be
/// withdrawn ([`Self::cancel`]); every other call answers at once (an
/// implementation over a channel bounds it and denies when it is late).
/// Every [`ActAllowance`] it hands out comes back exactly once: in
/// [`Self::confirm_act`], or in [`Self::release`] when it will not be used
/// (a refusal, an early return, a panic). Every open [`Ticket`] ends with an
/// answer or a [`Self::cancel`], a panic in the wait included.
pub trait ActPolicy: Send + Sync {
    /// Somebody can be asked on this device, now.
    fn available(&self) -> bool;
    fn decide_act(&self, consumer: &ActConsumer, labels: &BTreeSet<Label>, request: &ActRequest) -> ActDecision;
    /// Waits up to `wait` for the answer; None = still open.
    fn answer(&self, ticket: &Ticket, wait: Duration) -> Option<ActAnswer>;
    /// The last check, right before the call is sent. `Err` = the reason.
    fn confirm_act(&self, allowance: ActAllowance, labels: &BTreeSet<Label>, sending_sha256: &str) -> Result<ActCleared, String>;
    /// An allowance that will not be used (`ede-secrets`
    /// `Policy::release_act`): a `once` ends at once; a session allowance
    /// releases nothing, its grant stays as it was. `Err` = the policy's
    /// reason word, logged; nothing is sent either way.
    fn release(&self, allowance: ActAllowance) -> Result<(), String>;
    /// Withdraws a question: an answer that still comes counts for nothing.
    fn cancel(&self, consumer: &ActConsumer, ticket: &Ticket);
    /// The tree's root session ended: every grant and open question of the
    /// tree is over.
    fn tree_ended(&self, consumer: &ActConsumer);
}

/// No secrets broker (macOS, Windows, no sealed seat, and for now every
/// device): nobody can be asked, so no effect runs.
pub struct NoBroker;

impl NoBroker {
    const WORD: &'static str = "no_confirmation_possible";
}

impl ActPolicy for NoBroker {
    fn available(&self) -> bool {
        false
    }
    fn decide_act(&self, _: &ActConsumer, _: &BTreeSet<Label>, _: &ActRequest) -> ActDecision {
        ActDecision::Deny(Self::WORD.into())
    }
    fn answer(&self, _: &Ticket, _: Duration) -> Option<ActAnswer> {
        Some(ActAnswer::Deny(Self::WORD.into()))
    }
    fn confirm_act(&self, _: ActAllowance, _: &BTreeSet<Label>, _: &str) -> Result<ActCleared, String> {
        Err(Self::WORD.into())
    }
    fn release(&self, _: ActAllowance) -> Result<(), String> {
        Ok(())
    }
    fn cancel(&self, _: &ActConsumer, _: &Ticket) {}
    fn tree_ended(&self, _: &ActConsumer) {}
}
