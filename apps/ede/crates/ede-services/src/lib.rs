//! `arcos-services` (#EDE-13): the desktop's services, one per domain over
//! the daemons the distribution already runs. Each [`Service`] gives a
//! JSON `snapshot` (what a settings page or the panel binds) and
//! `actions` (what a page's button or an agent's tool calls), with the
//! eCore capability each action needs. Two faces share one [`Registry`]:
//!
//! - the **data source** ([`socket`]): ede-protocol framing, `get`, `call`,
//!   `subscribe` (a `services.changed` event per domain whose snapshot
//!   moved; each domain polled on its own thread at its own
//!   [`Service::interval`], only while someone subscribes), over the
//!   connections the compositor hands its intake (#EDE-172 P13, each with
//!   the capabilities of the principal that asked) or, with `[session]
//!   helpers = "units"` (as before eDE's flip, P14; in a real session only
//!   from root's policy file),
//!   `$XDG_RUNTIME_DIR/exponential-desktop/services.sock`;
//! - the **MCP face** ([`mcp`]): eMCP's loopback server with one tool per
//!   action plus `<domain>_get`, grants per agent session with the
//!   capabilities they may use, and an `mcp_calls`-shaped audit row per
//!   call in `$XDG_STATE_HOME/arcos/mcp-audit.jsonl` (audit.json's columns).
//!   #EDE-172: it is not started and mints no bearer over a socket until
//!   agents reach it through a relay of their own.
//!
//! #EDE-316: a domain may be the person's alone ([`Service::person_only`],
//! today `secrets` and `mail`): it exists only in the daemon the compositor runs
//! ([`domains::served`], never in the command line's or the units'
//! registry), answers only connections the compositor handed over marked
//! as the person's (asked by the shell it started itself, known by its
//! connection: `Handed::person`), its `services.changed` events go to those
//! alone, and the MCP face lists none of it ([`mcp::tools`]).
//!
//! Behaviour follows what Cinnamon's applets and settings do with the same
//! daemons; no code is shared with them. `tests/tools.rs` pins the tool list
//! (`arcos-services tools`): a new field or action lands there too.

pub mod domains;
pub mod mcp;
pub mod socket;

use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Mutex,
    time::Duration,
};

use ede_protocol::Capability;
use serde_json::{json, Value};

/// One action a domain offers.
#[derive(Debug, Clone)]
pub struct ActionSpec {
    pub name: &'static str,
    pub description: &'static str,
    /// JSON schema of the arguments (`{"type": "object", …}`).
    pub schema: Value,
    /// `None` = any caller; `Some(cap)` = the grant must hold it.
    pub capability: Option<Capability>,
}

impl ActionSpec {
    pub fn new(name: &'static str, description: &'static str, properties: Value, required: &[&str], capability: Option<Capability>) -> Self {
        Self { name, description, schema: json!({"type": "object", "properties": properties, "required": required, "additionalProperties": false}), capability }
    }
}

/// A domain over a daemon.
pub trait Service: Send + Sync {
    fn name(&self) -> &'static str;
    fn description(&self) -> &'static str;
    /// The current state as a page binds it; `available: false` with a
    /// `reason` when the daemon is missing.
    fn snapshot(&self) -> Value;
    fn actions(&self) -> Vec<ActionSpec>;
    fn call(&self, action: &str, args: &Value) -> Result<Value, String>;
    /// How often the poll looks (an action makes it look at once).
    fn interval(&self) -> Duration {
        Duration::from_secs(2)
    }
    /// #EXP-2555: the bus signals that mean this domain moved (its daemon's
    /// own signals, its name's owner changing). While they are heard, the
    /// poll looks when one arrives, and every [`WATCHED_INTERVAL`] only as
    /// a backstop, instead of every [`Service::interval`].
    fn watches(&self) -> Vec<Watch> {
        Vec::new()
    }
    /// #EDE-316: only the person may read or act on this domain: the
    /// connections the compositor handed over marked as the shell's own
    /// (`Handed::person`). It is never an MCP tool ([`mcp::tools`]), no
    /// other connection gets its snapshot, its actions or its events.
    fn person_only(&self) -> bool {
        false
    }
    /// #AOS-5: the daemon serves from now on: what a domain does on its own
    /// starts here, never where it is made. `moved` makes the poll look at
    /// once.
    fn start(&self, moved: Box<dyn Fn() + Send + Sync>) {
        drop(moved);
    }
}

/// #EDE-316: the person-only domains by name ([`Service::person_only`]),
/// for a client that must keep them apart without asking (the shell keeps
/// them off the feed every document binds). A test holds it to the served
/// domains.
pub const PERSON_ONLY: &[&str] = &["secrets", "mail"];

/// The session of the compositor's root grant (its `ROOT_SESSION`). Not
/// the person's mark (#EDE-316): a `control.toml` binary holds it
/// too; the compositor marks the shell's own
/// connections (`Handed::person`).
pub const SHELL_SESSION: &str = "exponential-shell";

/// #EXP-2555: one bus match rule a domain is nudged by ([`Service::watches`]).
#[derive(Clone, Debug, PartialEq)]
pub struct Watch {
    pub session_bus: bool,
    pub rule: String,
}

impl Watch {
    /// Every signal `name` (a well-known bus name) sends on the system bus,
    /// and its owner changing (the daemon starting or stopping).
    pub fn system_daemon(name: &str) -> Vec<Watch> {
        vec![
            Watch { session_bus: false, rule: format!("type='signal',sender='{name}'") },
            Watch { session_bus: false, rule: format!("type='signal',sender='org.freedesktop.DBus',member='NameOwnerChanged',arg0='{name}'") },
        ]
    }
}

/// #EXP-2555: a watched domain's backstop look (a signal makes it look at once).
pub const WATCHED_INTERVAL: Duration = Duration::from_secs(60);

/// Every domain, and the last snapshot the poll broadcast of each.
pub struct Registry {
    services: Vec<Box<dyn Service>>,
    /// The poll's baseline: only the poll writes it (#EDE-135: a `get`
    /// that stored its look here ate the change the poll would have sent).
    snapshots: Mutex<BTreeMap<String, Value>>,
    /// Domains an action ran on since their last look.
    nudged: Mutex<BTreeSet<String>>,
    /// #EXP-2555: the poll threads sleep on this until their next look is
    /// due, an action nudges them or a subscriber arrives (they woke every
    /// 200 ms each, ~55 wakeups a second, to check).
    wake: (Mutex<u64>, std::sync::Condvar),
    /// #EXP-2555: domains whose bus signals are heard right now.
    watched: Mutex<BTreeSet<String>>,
}

impl Default for Registry {
    fn default() -> Self {
        Self::new(domains::all())
    }
}

impl Registry {
    pub fn new(services: Vec<Box<dyn Service>>) -> Self {
        Self { services, snapshots: Mutex::new(BTreeMap::new()), nudged: Mutex::new(BTreeSet::new()), wake: (Mutex::new(0), std::sync::Condvar::new()), watched: Mutex::new(BTreeSet::new()) }
    }

    pub fn names(&self) -> Vec<&'static str> {
        self.services.iter().map(|s| s.name()).collect()
    }

    pub fn service(&self, name: &str) -> Option<&dyn Service> {
        self.services.iter().find(|s| s.name() == name).map(|s| s.as_ref())
    }

    /// A fresh snapshot of `name` (the poll's baseline stays as it is).
    pub fn snapshot(&self, name: &str) -> Option<Value> {
        Some(self.service(name)?.snapshot())
    }

    /// The poll's look at `name`: its snapshot when it moved since the last look.
    pub fn refresh_one(&self, name: &str) -> Option<Value> {
        let value = self.service(name)?.snapshot();
        let mut snaps = self.snapshots.lock().unwrap_or_else(|p| p.into_inner());
        (snaps.get(name) != Some(&value)).then(|| {
            snaps.insert(name.to_string(), value.clone());
            value
        })
    }

    /// Refreshes every domain in turn; the names whose snapshot changed.
    pub fn refresh(&self) -> Vec<(String, Value)> {
        self.names().into_iter().filter_map(|name| Some((name.to_string(), self.refresh_one(name)?))).collect()
    }

    /// The poll interval of `name`: [`WATCHED_INTERVAL`] while its signals
    /// are heard ([`Registry::set_watched`]), else its own.
    pub fn interval(&self, name: &str) -> Option<Duration> {
        let own = self.service(name)?.interval();
        Some(if self.watched.lock().unwrap_or_else(|p| p.into_inner()).contains(name) { own.max(WATCHED_INTERVAL) } else { own })
    }

    /// #EXP-2555: whether `name`'s bus signals are heard (a watch thread
    /// subscribed, or lost its bus).
    pub fn set_watched(&self, name: &str, on: bool) {
        let mut watched = self.watched.lock().unwrap_or_else(|p| p.into_inner());
        if on {
            watched.insert(name.to_string());
        } else {
            watched.remove(name);
        }
    }

    /// #EXP-2555: `name` moved (a bus signal): its poll looks now.
    pub fn nudge(&self, name: &str) {
        self.nudged.lock().unwrap_or_else(|p| p.into_inner()).insert(name.to_string());
        self.wake_polls();
    }

    /// #EXP-2555: wakes every poll thread (an action nudged one, a
    /// subscriber arrived).
    pub fn wake_polls(&self) {
        *self.wake.0.lock().unwrap_or_else(|p| p.into_inner()) += 1;
        self.wake.1.notify_all();
    }

    /// The wake count a poll thread last saw ([`Registry::wait_poll`]).
    pub fn poll_generation(&self) -> u64 {
        *self.wake.0.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Sleeps until [`Registry::wake_polls`] ran after `seen`, or `timeout`;
    /// the wake count now.
    pub fn wait_poll(&self, seen: u64, timeout: Duration) -> u64 {
        let guard = self.wake.0.lock().unwrap_or_else(|p| p.into_inner());
        let (guard, _) = self.wake.1.wait_timeout_while(guard, timeout, |n| *n == seen).unwrap_or_else(|p| p.into_inner());
        *guard
    }

    /// Whether an action ran on `name` since this was last asked.
    pub fn take_nudge(&self, name: &str) -> bool {
        self.nudged.lock().unwrap_or_else(|p| p.into_inner()).remove(name)
    }

    pub fn last(&self, name: &str) -> Option<Value> {
        self.snapshots.lock().unwrap_or_else(|p| p.into_inner()).get(name).cloned()
    }

    /// #EDE-316: whether `name` is the person's alone ([`Service::person_only`]).
    pub fn person_only(&self, name: &str) -> bool {
        self.service(name).is_some_and(|s| s.person_only())
    }

    /// The domains a caller sees: a person-only one only for the person.
    pub fn names_for(&self, person: bool) -> Vec<&'static str> {
        self.services.iter().filter(|s| person || !s.person_only()).map(|s| s.name()).collect()
    }

    /// A fresh snapshot of `name` for a caller who is the person or not; a
    /// person-only domain refuses everyone else.
    pub fn snapshot_as(&self, name: &str, person: bool) -> Result<Value, CallError> {
        let s = self.service(name).ok_or_else(|| CallError::Unknown(format!("no domain {name}")))?;
        if s.person_only() && !person {
            tracing::warn!(domain = name, "refused a snapshot: not the shell's connection");
            return Err(CallError::NotPerson);
        }
        Ok(s.snapshot())
    }

    /// Runs `action` of `domain` for a caller holding `held` capabilities
    /// who is not the person (a person-only domain refuses it).
    pub fn call(&self, domain: &str, action: &str, args: &Value, held: &[Capability]) -> Result<Value, CallError> {
        self.call_as(domain, action, args, held, false)
    }

    /// [`Registry::call`] for a caller who is the person (`person`: the
    /// compositor marked the connection as the shell's own) or not.
    pub fn call_as(&self, domain: &str, action: &str, args: &Value, held: &[Capability], person: bool) -> Result<Value, CallError> {
        let s = self.service(domain).ok_or_else(|| CallError::Unknown(format!("no domain {domain}")))?;
        if s.person_only() && !person {
            // The action's name only: never its arguments.
            tracing::warn!(domain, action, "refused a call: not the shell's connection");
            return Err(CallError::NotPerson);
        }
        let spec = s.actions().into_iter().find(|a| a.name == action).ok_or_else(|| CallError::Unknown(format!("{domain} has no action {action}")))?;
        if let Some(cap) = spec.capability {
            if !held.contains(&cap) {
                return Err(CallError::Denied(cap));
            }
        }
        if let Some(missing) = required_missing(&spec.schema, args) {
            return Err(CallError::Invalid(format!("missing argument {missing}")));
        }
        let result = s.call(action, args).map_err(CallError::Failed);
        // Whatever it did shows at the domain's next look, not its interval's end.
        self.nudged.lock().unwrap_or_else(|p| p.into_inner()).insert(domain.to_string());
        self.wake_polls();
        result
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum CallError {
    Unknown(String),
    Denied(Capability),
    Invalid(String),
    Failed(String),
    /// #EDE-316: a person-only domain, asked by someone else.
    NotPerson,
}

impl std::fmt::Display for CallError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CallError::Unknown(m) | CallError::Invalid(m) | CallError::Failed(m) => f.write_str(m),
            CallError::Denied(c) => write!(f, "needs the {} capability", c.as_str()),
            CallError::NotPerson => f.write_str("only the person's own connection (the shell's) may use this domain"),
        }
    }
}

fn required_missing(schema: &Value, args: &Value) -> Option<String> {
    schema["required"].as_array()?.iter().filter_map(Value::as_str).find(|k| args.get(k).is_none()).map(String::from)
}

/// `$XDG_RUNTIME_DIR/exponential-desktop/services.sock`.
pub fn socket_path() -> std::path::PathBuf {
    let runtime = std::env::var_os("XDG_RUNTIME_DIR").map(std::path::PathBuf::from).unwrap_or_else(std::env::temp_dir);
    runtime.join("exponential-desktop").join("services.sock")
}

/// A snapshot for a domain whose daemon is not there.
pub fn unavailable(reason: impl Into<String>) -> Value {
    json!({ "available": false, "reason": reason.into() })
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Echo;
    impl Service for Echo {
        fn name(&self) -> &'static str {
            "echo"
        }
        fn description(&self) -> &'static str {
            "a test"
        }
        fn snapshot(&self) -> Value {
            json!({"available": true, "n": 1})
        }
        fn actions(&self) -> Vec<ActionSpec> {
            vec![ActionSpec::new("say", "say it", json!({"text": {"type": "string"}}), &["text"], Some(Capability::System)), ActionSpec::new("ping", "pong", json!({}), &[], None)]
        }
        fn call(&self, action: &str, args: &Value) -> Result<Value, String> {
            Ok(json!({"action": action, "args": args}))
        }
    }

    #[test]
    fn calls_check_the_capability_and_the_required_arguments() {
        let r = Registry::new(vec![Box::new(Echo)]);
        assert_eq!(r.call("echo", "ping", &json!({}), &[]).unwrap()["action"], "ping");
        assert_eq!(r.call("echo", "say", &json!({"text": "hi"}), &[]), Err(CallError::Denied(Capability::System)));
        assert_eq!(r.call("echo", "say", &json!({}), &[Capability::System]), Err(CallError::Invalid("missing argument text".into())));
        assert!(r.call("echo", "say", &json!({"text": "hi"}), &[Capability::System]).is_ok());
        assert!(matches!(r.call("nope", "x", &json!({}), &[]), Err(CallError::Unknown(_))));
        assert_eq!(r.refresh().len(), 1, "the first refresh reports every domain");
        assert!(r.refresh().is_empty(), "nothing moved");
        assert_eq!(r.last("echo").unwrap()["n"], 1);
        assert!(r.take_nudge("echo") && !r.take_nudge("echo"), "the calls nudged the poll once");
    }

    /// #EXP-2555: a watched domain polls only as a backstop, and a signal's
    /// nudge makes it look at once.
    #[test]
    fn a_watched_domain_waits_for_its_signals() {
        let r = Registry::new(vec![Box::new(Echo)]);
        assert_eq!(r.interval("echo"), Some(Duration::from_secs(2)));
        r.set_watched("echo", true);
        assert_eq!(r.interval("echo"), Some(WATCHED_INTERVAL));
        let seen = r.poll_generation();
        r.nudge("echo");
        assert!(r.poll_generation() > seen && r.take_nudge("echo"), "the nudge woke the poll for that domain");
        r.set_watched("echo", false);
        assert_eq!(r.interval("echo"), Some(Duration::from_secs(2)), "a lost bus polls on the domain's own interval again");
        assert_eq!(Watch::system_daemon("org.example.D")[0].rule, "type='signal',sender='org.example.D'");
    }

    /// #EXP-2555: a poll thread sleeps until its look is due, and an action
    /// wakes it at once (it woke every 200 ms to check).
    #[test]
    fn an_action_wakes_a_sleeping_poll() {
        let r = std::sync::Arc::new(Registry::new(vec![Box::new(Echo)]));
        let seen = r.poll_generation();
        let started = std::time::Instant::now();
        assert_eq!(r.wait_poll(seen, Duration::from_millis(50)), seen, "nothing woke it: the timeout ends the wait");
        assert!(started.elapsed() >= Duration::from_millis(50));
        let waiter = {
            let r = r.clone();
            std::thread::spawn(move || {
                let t = std::time::Instant::now();
                (r.wait_poll(seen, Duration::from_secs(30)), t.elapsed())
            })
        };
        std::thread::sleep(Duration::from_millis(20));
        r.call("echo", "ping", &json!({}), &[]).unwrap();
        let (now, waited) = waiter.join().unwrap();
        assert!(now > seen && waited < Duration::from_secs(5), "the action woke the poll ({waited:?})");
    }
}
