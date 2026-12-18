//! Shared by the policy tests (#EDE-316): the fixture's catalog, a policy
//! over in-memory stores and log, and the flow helpers.
#![allow(dead_code)]

use std::{
    collections::BTreeSet,
    sync::{Arc, Mutex},
};

use ede_secrets::{
    adapter::{BackendId, ItemId, ItemKind},
    audit::{MemoryHead, MemorySink},
    grants::{MemoryGrants, MemorySettings},
    policy::*,
};
use serde_json::Value;

pub const FIXTURE: &str = include_str!("../../../../../../packages/ede/fixtures/secrets-policy.json");

pub fn fixture() -> Value {
    serde_json::from_str(FIXTURE).unwrap()
}

/// The fixture's time.
/// The fixture's time; the tick (the boot-time clock, ms) starts elsewhere.
pub fn t0() -> Now {
    Now::new(UnixTime(fixture()["time"].as_u64().unwrap()), 100_000_000_000)
}

/// The catalog; clones share it, so a test can remove an item mid-flow.
#[derive(Clone)]
pub struct MemCatalog(pub Arc<Mutex<(Vec<ItemInfo>, Vec<(BackendId, String)>)>>);

impl Catalog for MemCatalog {
    fn item(&self, item: &ItemRef) -> Option<ItemInfo> {
        self.0.lock().unwrap().0.iter().find(|i| i.item == *item).cloned()
    }
    fn backend_name(&self, backend: &BackendId) -> Option<String> {
        self.0.lock().unwrap().1.iter().find(|(b, _)| b == backend).map(|(_, n)| n.clone())
    }
}

impl MemCatalog {
    pub fn from_fixture() -> Self {
        let f = fixture();
        let items = f["items"].as_array().unwrap().iter().map(|i| ItemInfo {
            item: ItemRef { backend: BackendId(i["backend"].as_str().unwrap().into()), id: ItemId(i["id"].as_str().unwrap().into()) },
            name: i["name"].as_str().unwrap().into(),
            kind: serde_json::from_value::<ItemKind>(i["kind"].clone()).unwrap(),
            folder: serde_json::from_value(i["folder"].clone()).unwrap(),
        }).collect();
        let backends = f["backends"].as_array().unwrap().iter().map(|b| (BackendId(b["id"].as_str().unwrap().into()), b["name"].as_str().unwrap().into())).collect();
        Self(Arc::new(Mutex::new((items, backends))))
    }

    pub fn remove(&self, id: &str) {
        self.0.lock().unwrap().0.retain(|i| i.item.id.0 != id);
    }
}

pub struct Rig {
    pub policy: Policy,
    pub seat: SealedSeat,
    pub head: MemoryHead,
    pub log: MemorySink,
    pub settings: MemorySettings,
    pub standing: MemoryGrants,
    pub catalog: MemCatalog,
}

impl Rig {
    pub fn new() -> Self {
        let log = MemorySink::default();
        let settings = MemorySettings::default();
        let standing = MemoryGrants::default();
        let catalog = MemCatalog::from_fixture();
        let head = MemoryHead::default();
        let audit = testing::audit_open(Box::new(log.clone()), Box::new(head.clone()), UnixTime(0)).unwrap();
        let (policy, seat) = Policy::new(Box::new(catalog.clone()), Box::new(settings.clone()), Box::new(standing.clone()), audit).unwrap();
        Self { policy, seat, head, log, settings, standing, catalog }
    }

    /// Decides; the decision must be Ask.
    pub fn ask(&mut self, consumer: &Consumer, request: Request, now: Now) -> Prompt {
        match self.policy.decide(consumer, &own(), &clean(), request, now) {
            Decision::Ask { ticket } => ticket,
            other => panic!("expected ask, got {other:?}"),
        }
    }

    /// The person answers `prompt` with `choice` on the (test) sealed prompt.
    pub fn answer(&mut self, prompt: &Prompt, choice: Choice, now: Now) -> Result<Approval, DenyReason> {
        let proof = self.seat.answered(prompt, Answer::Use(choice));
        self.policy.approve(prompt.ticket, prompt.digest, choice, proof, now)
    }

    /// Asks and approves; returns the allowance for the asked request.
    pub fn grant(&mut self, consumer: &Consumer, request: Request, choice: Choice, now: Now) -> Allowance {
        let prompt = self.ask(consumer, request, now);
        match self.answer(&prompt, choice, now) {
            Ok(Approval::Granted { allowance, .. }) => allowance,
            other => panic!("expected a grant, got {other:?}"),
        }
    }

    /// "Always allow" for agent sessions, through a confirmed change.
    pub fn always_allow(&mut self, item: &str, operation: Operation, destination: DestinationKind, now: Now) {
        let change = Change::CreateStanding { holder: ede_secrets::grants::Holder::AnySession, item: item_ref(item), operations: [operation].into(), destination, field: None };
        let prompt = self.policy.request_change(&person(), change, now).unwrap();
        let proof = self.seat.answered(&prompt, Answer::Change(true));
        self.policy.confirm_change(prompt.ticket, prompt.digest, true, proof, now).unwrap();
    }

    /// Time passing as the service sees it: a sweep at least every five
    /// minutes (a larger step is a clock jump).
    pub fn walk(&mut self, from: Now, to: Now) {
        let mut at = from;
        while at.tick + 300_000 < to.tick {
            at = at.plus(300);
            self.policy.sweep(at).unwrap();
        }
        self.policy.sweep(to).unwrap();
    }

    pub fn lines(&self) -> Vec<Value> {
        self.log.lines().iter().map(|l| serde_json::from_str(l).unwrap()).collect()
    }

    pub fn last(&self) -> Value {
        self.lines().pop().expect("a log line")
    }
}

/// What a tree holds when it has read nothing outside.
pub fn clean() -> BTreeSet<Label> {
    BTreeSet::new()
}

/// The spaces the consumer under test owns (the fixture's default).
pub fn own() -> BTreeSet<SpaceId> {
    fixture()["spaces"].as_array().unwrap().iter().map(|s| s.as_u64().unwrap() as SpaceId).collect()
}

pub fn item_ref(id: &str) -> ItemRef {
    ItemRef { backend: BackendId("vault".into()), id: ItemId(id.into()) }
}

pub fn session(id: &str) -> Consumer {
    Consumer::from_channel("session", Some(id), None).unwrap()
}

pub fn package(hash: &str) -> Consumer {
    Consumer::from_channel("package", Some("forge-wrapper"), Some(hash)).unwrap()
}

pub fn person() -> Consumer {
    Consumer::from_channel("person", None, None).unwrap()
}

pub fn request(item: &str, operation: Operation, destination: Destination) -> Request {
    let payload = if matches!(operation, Operation::Sign | Operation::UsePasskey) { b"data-to-sign".to_vec() } else { Vec::new() };
    Request { item: item_ref(item), operation, destination, payload }
}

pub fn login(item: &str) -> Request {
    request(item, Operation::UseLogin, Destination::Pipe)
}

pub fn sign(item: &str) -> Request {
    request(item, Operation::Sign, Destination::Pipe)
}
