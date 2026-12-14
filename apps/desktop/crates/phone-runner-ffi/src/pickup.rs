//! Which session the phone takes next. A phone runs ONE turn at a time
//! (one model in memory, one CPU budget): the plan names at most one step,
//! decided on the runner core's work ([`WorkItem`], [`WorkMessage`]) like
//! the desktop's `coding::pickup`, from the rows the app already syncs.
//!
//! - A queued session targeted at this phone with the `local` agent:
//!   [`PickupStep::Start`] (claim, brief, run its first prompt).
//! - A started one with a person's line it has not consumed:
//!   [`PickupStep::Continue`] with those lines, oldest first.
//! - Anything else (another agent, another device, ended): not ours.
//!
//! Started sessions go first (a conversation in progress before a new one),
//! then in the order the app lists them (oldest first).

use runner_core::{WorkItem, WorkMessage};

use crate::limits::{hold_reason, HoldReason, PhoneConditions, RunnerLimits};
use crate::LOCAL_AGENT;

/// A session row as the app syncs it (the columns the pickup reads).
#[derive(Debug, Clone, Default, PartialEq, uniffi::Record)]
pub struct PickupSession {
    pub id: String,
    pub root_id: Option<String>,
    pub parent_id: Option<String>,
    pub device_id: Option<String>,
    pub cli: Option<String>,
    pub model: Option<String>,
    pub status: Option<String>,
}

/// A message row of one of those sessions.
#[derive(Debug, Clone, Default, PartialEq, uniffi::Record)]
pub struct PickupMessage {
    pub id: String,
    pub session_id: String,
    pub author_kind: Option<String>,
    /// The card's kind; `None` for a plain line.
    pub card_kind: Option<String>,
    pub consumed_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, uniffi::Enum)]
pub enum PickupStep {
    /// Claim it, read its brief, run the brief's prompt.
    Start { session_id: String, model: Option<String> },
    /// Run these lines (consume them first).
    Continue {
        session_id: String,
        model: Option<String>,
        message_ids: Vec<String>,
    },
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct PickupPlan {
    pub step: Option<PickupStep>,
    /// The phone holds its work (the step is then `None`).
    pub held: Option<HoldReason>,
    /// Sessions with work waiting here (the held or the next ones).
    pub waiting: u32,
}

impl From<&PickupSession> for WorkItem {
    fn from(row: &PickupSession) -> Self {
        WorkItem {
            id: row.id.clone(),
            root_id: row.root_id.clone(),
            parent_id: row.parent_id.clone(),
            device_id: row.device_id.clone(),
            cli: row.cli.clone(),
            model: row.model.clone(),
            status: row.status.clone(),
            ..WorkItem::default()
        }
    }
}

impl From<&PickupMessage> for WorkMessage {
    fn from(row: &PickupMessage) -> Self {
        WorkMessage {
            id: row.id.clone(),
            session_id: row.session_id.clone(),
            author_kind: row.author_kind.clone(),
            card: row.card_kind.as_ref().map(|kind| serde_json::json!({ "kind": kind })),
            consumed_at: row.consumed_at.clone(),
            ..WorkMessage::default()
        }
    }
}

/// This phone's: on `device_id`, the local agent, not ended.
pub fn is_ours(item: &WorkItem, device_id: &str) -> bool {
    item.on_device(device_id) && item.cli.as_deref() == Some(LOCAL_AGENT) && !item.is_ended()
}

/// The step for one item, if it has work.
pub fn step_for(item: &WorkItem, messages: &[WorkMessage]) -> Option<PickupStep> {
    if item.is_queued() {
        return Some(PickupStep::Start {
            session_id: item.id.clone(),
            model: item.model.clone(),
        });
    }
    let message_ids: Vec<String> = messages
        .iter()
        .filter(|line| line.session_id == item.id && line.is_queued() && line.card.is_none())
        .map(|line| line.id.clone())
        .collect();
    (!message_ids.is_empty()).then(|| PickupStep::Continue {
        session_id: item.id.clone(),
        model: item.model.clone(),
        message_ids,
    })
}

/// The plan over work-core types (what [`plan_pickup`] wraps).
pub fn plan(
    device_id: &str,
    items: &[WorkItem],
    messages: &[WorkMessage],
    running: &[String],
    held: Option<HoldReason>,
) -> PickupPlan {
    let mut steps: Vec<PickupStep> = items
        .iter()
        .filter(|item| is_ours(item, device_id) && !running.contains(&item.id))
        .filter_map(|item| step_for(item, messages))
        .collect();
    // Conversations in progress first; the sort is stable, so the app's
    // order stays within each group.
    steps.sort_by_key(|step| matches!(step, PickupStep::Start { .. }));
    let waiting = steps.len() as u32;
    let step = if held.is_some() || !running.is_empty() {
        None
    } else {
        steps.into_iter().next()
    };
    PickupPlan {
        step,
        held: if waiting > 0 { held } else { None },
        waiting,
    }
}

/// The next step for the phone `device_id` (its `devices.device_id`):
/// `running` = the sessions with a turn in flight here (any = no new
/// step), the limits and conditions decide a hold.
#[uniffi::export]
pub fn plan_pickup(
    device_id: String,
    sessions: Vec<PickupSession>,
    messages: Vec<PickupMessage>,
    running: Vec<String>,
    limits: RunnerLimits,
    conditions: PhoneConditions,
) -> PickupPlan {
    let items: Vec<WorkItem> = sessions.iter().map(WorkItem::from).collect();
    let messages: Vec<WorkMessage> = messages.iter().map(WorkMessage::from).collect();
    plan(&device_id, &items, &messages, &running, hold_reason(&limits, &conditions))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::limits::Thermal;

    const PHONE: &str = "phone-1";

    fn session(id: &str, status: &str) -> PickupSession {
        PickupSession {
            id: id.into(),
            device_id: Some(PHONE.into()),
            cli: Some(LOCAL_AGENT.into()),
            model: Some("qwen3.5-2b".into()),
            status: Some(status.into()),
            ..PickupSession::default()
        }
    }

    fn line(id: &str, session_id: &str, consumed: bool) -> PickupMessage {
        PickupMessage {
            id: id.into(),
            session_id: session_id.into(),
            author_kind: Some("user".into()),
            card_kind: None,
            consumed_at: consumed.then(|| "2026-12-13T10:00:00Z".to_string()),
        }
    }

    fn limits() -> RunnerLimits {
        RunnerLimits {
            enabled: true,
            ..RunnerLimits::default()
        }
    }

    fn fine() -> PhoneConditions {
        PhoneConditions {
            charging: true,
            battery_percent: 80,
            low_power: false,
            thermal: Thermal::Nominal,
        }
    }

    fn go(sessions: Vec<PickupSession>, messages: Vec<PickupMessage>, running: Vec<String>) -> PickupPlan {
        plan_pickup(PHONE.into(), sessions, messages, running, limits(), fine())
    }

    #[test]
    fn a_queued_local_session_starts() {
        let plan = go(vec![session("s1", "queued")], vec![], vec![]);
        assert_eq!(
            plan.step,
            Some(PickupStep::Start {
                session_id: "s1".into(),
                model: Some("qwen3.5-2b".into())
            })
        );
        assert_eq!((plan.held, plan.waiting), (None, 1));
    }

    #[test]
    fn only_this_phones_local_sessions() {
        let mut other_device = session("a", "queued");
        other_device.device_id = Some("laptop".into());
        let mut claude = session("b", "queued");
        claude.cli = Some("claude".into());
        let ended = session("c", "ended");
        let plan = go(vec![other_device, claude, ended], vec![], vec![]);
        assert_eq!((plan.step, plan.waiting), (None, 0));
    }

    #[test]
    fn a_conversation_in_progress_goes_first_with_its_new_lines() {
        let mut card = line("m3", "s2", false);
        card.card_kind = Some("question".into());
        let plan = go(
            vec![session("s1", "queued"), session("s2", "idle")],
            vec![line("m1", "s2", true), line("m2", "s2", false), card, line("m4", "s2", false)],
            vec![],
        );
        assert_eq!(
            plan.step,
            Some(PickupStep::Continue {
                session_id: "s2".into(),
                model: Some("qwen3.5-2b".into()),
                message_ids: vec!["m2".into(), "m4".into()]
            })
        );
        assert_eq!(plan.waiting, 2);
    }

    #[test]
    fn one_turn_at_a_time() {
        let plan = go(vec![session("s1", "running"), session("s2", "queued")], vec![], vec!["s1".into()]);
        assert_eq!((plan.step, plan.waiting), (None, 1));
    }

    #[test]
    fn a_held_phone_says_why_only_when_work_waits() {
        let hot = PhoneConditions {
            thermal: Thermal::Serious,
            ..fine()
        };
        let plan = plan_pickup(PHONE.into(), vec![session("s1", "queued")], vec![], vec![], limits(), hot.clone());
        assert_eq!((plan.step, plan.held), (None, Some(HoldReason::TooHot)));
        let idle = plan_pickup(PHONE.into(), vec![], vec![], vec![], limits(), hot);
        assert_eq!(idle.held, None);
    }
}
